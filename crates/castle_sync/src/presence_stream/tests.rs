use super::*;
use crate::{InkKind, LivePeer, LiveStroke, NoteCaret};
use std::{cell::Cell, sync::Arc};

#[test]
fn negotiate_both_stream_versions_and_fall_back_without_consuming_a_sample() -> Result<()> {
    let id = iroh::SecretKey::generate().public();
    let (sender, mut connections) = tokio::sync::mpsc::channel(2);
    Client::register_host(id, sender)?;
    let client = Client::new(&format!("iroh://{id}"), "1".repeat(64))?;
    let host = peer::runtime()?.spawn(async move {
        for body in ["true", r#"{"version":0,"peers":[]}"#] {
            let mut stream = connections.recv().await.unwrap();
            const REQUEST: &[u8] = b"POST /v1/sync HTTP/1.1";
            let mut start = [0; REQUEST.len()];
            stream.read_exact(&mut start).await.unwrap();
            assert_eq!(&start, REQUEST);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        }
        for protocol in [Protocol::Json, Protocol::Protobuf] {
            let mut stream = connections.recv().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
            }
            let headers = String::from_utf8(request).unwrap().to_ascii_lowercase();
            let upgrades: Vec<_> = headers
                .lines()
                .filter_map(|s| s.strip_prefix("upgrade: "))
                .collect();
            // The original host only looks at the first header.
            assert_eq!(upgrades, ["castle-presence/1", "castle-presence/2"]);
            let response = format!(
                "HTTP/1.1 101 Switching Protocols\r\nConnection: upgrade\r\nUpgrade: {}\r\n\r\n",
                protocol.name()
            );
            let mut data = response.into_bytes();
            data.extend(Codec::new(protocol).pack(page(1, drawing(8))).unwrap());
            stream.write_all(&data).await.unwrap();
        }
    });
    let project = "a".repeat(32);
    assert!(!client.publish_presence(&project, async || panic!("consumed sample"))?);
    assert!(!client.subscribe_presence(&project, |_| panic!("unexpected frame"))?);
    for _ in 0..2 {
        let mut received = None;
        assert!(client.subscribe_presence(&project, |p| {
            received = Some(p);
            false
        })?);
        assert_eq!(received, Some(page(1, drawing(8))));
    }
    peer::runtime()?.block_on(host)?;
    Ok(())
}

#[tokio::test]
async fn a_delayed_ack_limits_sampling_and_resumes_with_the_latest_value() -> Result<()> {
    let (sender, mut reader) = tokio::io::duplex(4096);
    let latest = Cell::new(0);
    let samples = Cell::new(0);
    let write = send(Protocol::Protobuf, sender, async || {
        samples.set(samples.get() + 1);
        Ok(Some(PresencePage {
            version: latest.get(),
            peers: vec![],
        }))
    });
    let read = async {
        let mut codec = Codec::<PresencePage>::new(Protocol::Protobuf);
        for _ in 0..WINDOW {
            assert_eq!(codec.read(&mut reader).await?.version, 0);
        }
        assert_eq!(samples.get(), WINDOW);
        latest.set(99);
        reader.write_u8(1).await?;
        assert_eq!(codec.read(&mut reader).await?.version, 99);
        assert_eq!(samples.get(), WINDOW + 1);
        Ok(())
    };
    tokio::select! {
        result = write => panic!("sender stopped: {result:?}"),
        result = timeout(Duration::from_secs(2), read) => result?,
    }
}

#[tokio::test]
async fn growing_ink_reuses_only_the_previous_transmitted_frame() -> Result<()> {
    let first = serde_json::to_vec(&drawing(500))?;
    let last = serde_json::to_vec(&drawing(512))?;
    let frame = encode(&last, &first)?;
    assert!(frame.len() < last.len() / 4);
    assert_eq!(
        read_frame(&mut frame.as_slice(), VIEW_LIMIT, &first).await?,
        last
    );
    let fresh = encode(&last, &[])?;
    assert_eq!(
        read_frame(&mut fresh.as_slice(), VIEW_LIMIT, &[]).await?,
        last
    );
    Ok(())
}

#[tokio::test]
async fn oversized_and_malformed_frames_are_rejected_before_delivery() {
    for (size, length) in [(VIEW_LIMIT + 1, 1), (64, 65), (128, 0), (256, 2)] {
        let mut frame = Vec::new();
        frame.extend_from_slice(&(size as u32).to_be_bytes());
        frame.extend_from_slice(&u32::to_be_bytes(length));
        frame.extend_from_slice(&[0, 0]);
        assert!(
            read_frame(&mut frame.as_slice(), VIEW_LIMIT, &[])
                .await
                .is_err()
        );
    }
}

fn drawing(count: usize) -> LiveView {
    let point = |i: usize| {
        (
            12.25 + 2.5 * i as f64,
            250.5 + ((i * 13) % 97) as f64 * 0.25,
        )
    };
    LiveView::Canvas {
        path: "Team/Roadmap.canvas".into(),
        cursor: Some(point(count.saturating_sub(1))),
        ink: if count == 0 {
            Vec::new()
        } else {
            vec![Arc::new(LiveStroke {
                id: "drawing-4b6efaf0f5014febba356b30162ffcb1".into(),
                kind: InkKind::Pen,
                width: 2.5,
                color: 0x55bbff,
                points: (0..count).map(point).collect(),
                nibs: (0..count).map(|i| [80 + (i % 57) as u8, 0]).collect(),
            })]
        },
    }
}

fn page(version: u64, view: LiveView) -> PresencePage {
    PresencePage {
        version,
        peers: vec![LivePeer {
            id: "bb10540aab97abab".into(),
            label: "Sam".into(),
            device: Some("iPad".into()),
            view,
        }],
    }
}

#[test]
fn hosts_prefer_v2_and_still_accept_v1_alone() {
    let mut headers = hyper::HeaderMap::new();
    headers.append("upgrade", "unknown".parse().unwrap());
    assert_eq!(Protocol::negotiate(&headers), None);
    headers.append("upgrade", "castle-presence/1".parse().unwrap());
    assert_eq!(Protocol::negotiate(&headers), Some(Protocol::Json));
    headers.append("upgrade", "castle-presence/2".parse().unwrap());
    assert_eq!(Protocol::negotiate(&headers), Some(Protocol::Protobuf));
}

#[test]
fn legacy_json_preserves_the_original_shape_and_pencil_bytes() -> Result<()> {
    let original = serde_json::json!({
        "kind":"canvas","path":"test.canvas","cursor":[30.25,-40.0],
        "ink":[{
            "version":1,"id":"stroke","kind":"highlighter","color":"#55bbff",
            "points":"10,20 30.25,-40","nibs":"6400645a","width":2.5
        }]
    });
    let view: LiveView = serde_json::from_value(original.clone())?;
    assert!(view.valid());
    assert_eq!(serde_json::to_value(&view)?, original);
    Ok(())
}

#[tokio::test]
async fn both_protocols_reconstruct_skipped_samples_corrections_and_clears() -> Result<()> {
    let mut corrected = drawing(510);
    let LiveView::Canvas { ink, .. } = &mut corrected else {
        unreachable!()
    };
    Arc::make_mut(&mut ink[0]).nibs[262] = [120, 30];
    let mut shortened = drawing(503);
    let LiveView::Canvas { ink, .. } = &mut shortened else {
        unreachable!()
    };
    Arc::make_mut(&mut ink[0]).points[500] = (-0.5, 14.75125);
    let mut moved = drawing(504);
    let LiveView::Canvas { path, cursor, .. } = &mut moved else {
        unreachable!()
    };
    *path = "other.canvas".into();
    *cursor = None;
    let trace = [
        Some(drawing(1)),
        Some(drawing(263)),
        Some(corrected),
        Some(shortened),
        Some(moved),
        Some(drawing(0)),
        None,
        Some(drawing(512)),
        Some(drawing(512)),
        Some(LiveView::Note {
            id: "論文".into(),
            caret: Some(NoteCaret {
                block: 5,
                cell: Some((0, 3)),
                offset: 14,
                upstream: true,
            }),
        }),
        Some(LiveView::Note {
            id: "論文".into(),
            caret: None,
        }),
        Some(LiveView::Library),
        Some(LiveView::Tasks),
        Some(LiveView::Calendar),
        Some(LiveView::Sheets),
        Some(LiveView::People),
        Some(LiveView::Project),
        None,
    ];
    for protocol in [Protocol::Json, Protocol::Protobuf] {
        let mut tx = Codec::new(protocol);
        let mut rx = Codec::<Option<LiveView>>::new(protocol);
        for expected in &trace {
            let bytes = tx.pack(expected.clone())?;
            assert_eq!(&rx.read(&mut bytes.as_slice()).await?, expected);
        }
    }
    Ok(())
}

#[test]
fn updates_are_relative_to_the_last_sent_board_and_reset_on_reconnect() -> Result<()> {
    let old = Some(drawing(511));
    let last = Some(drawing(512));
    let delta = last.protobuf(Some(&old));
    assert!(delta.len() < 64);
    assert_eq!(Option::<LiveView>::from_protobuf(&delta, Some(&old))?, last);
    assert!(Option::<LiveView>::from_protobuf(&delta, None).is_err());
    assert!(Option::<LiveView>::from_protobuf(&delta, Some(&Some(drawing(200)))).is_err());
    let fresh = last.protobuf(None);
    assert_eq!(Option::<LiveView>::from_protobuf(&fresh, None)?, last);
    Ok(())
}

#[tokio::test]
async fn pages_keep_the_right_strokes_when_peers_and_previews_reorder_or_leave() -> Result<()> {
    let mut tx = Codec::new(Protocol::Protobuf);
    let mut rx = Codec::<PresencePage>::new(Protocol::Protobuf);
    let mut current = page(1, drawing(100));
    let mut peer = page(1, drawing(15)).peers.remove(0);
    peer.id = "daa184f150947f65".into();
    current.peers.push(peer);
    let mut next = current.clone();
    next.version += 1;
    next.peers.reverse();
    let mut second = drawing(201);
    let LiveView::Canvas { ink, .. } = &mut second else {
        unreachable!()
    };
    Arc::make_mut(&mut ink[0]).id = "second".into();
    let LiveView::Canvas { ink: first, .. } = &mut next.peers[1].view else {
        unreachable!()
    };
    first.insert(0, ink[0].clone());
    let mut left = next.clone();
    left.version += 1;
    left.peers.remove(0);
    left.peers[0].view = second;
    let mut renamed = left.clone();
    renamed.version += 1;
    renamed.peers[0].label = "New name".into();
    for state in [
        current,
        next,
        left,
        renamed,
        PresencePage {
            version: 5,
            peers: vec![],
        },
    ] {
        let frame = tx.pack(state.clone())?;
        assert_eq!(rx.read(&mut frame.as_slice()).await?, state);
    }
    Ok(())
}

#[test]
fn reconstructed_previews_respect_the_original_json_budget() -> Result<()> {
    let mut ink = Vec::new();
    for i in 0..LiveStroke::MAX_STROKES {
        let LiveView::Canvas {
            ink: mut source, ..
        } = drawing(512)
        else {
            unreachable!()
        };
        let mut stroke = source.pop().unwrap();
        Arc::make_mut(&mut stroke).id = format!("stroke-{i}");
        ink.push(stroke);
        let expected = serde_json::to_vec(&ink)?.len() <= 32 * 1024;
        assert_eq!(LiveStroke::fits(&ink), expected);
        let view = Some(LiveView::Canvas {
            path: "board.canvas".into(),
            cursor: None,
            ink: ink.clone(),
        });
        assert_eq!(
            Option::<LiveView>::from_protobuf(&view.protobuf(None), None).is_ok(),
            expected
        );
    }
    assert!(!LiveStroke::fits(&ink));
    Ok(())
}

#[tokio::test]
async fn mixed_versions_relay_complete_views_across_skipped_pages() -> Result<()> {
    use Protocol::{Json, Protobuf};
    for (upload, download) in [(Json, Protobuf), (Protobuf, Json)] {
        let mut sender = Codec::new(upload);
        let mut host_in = Codec::<Option<LiveView>>::new(upload);
        let mut host_out = Codec::new(download);
        let mut listener = Codec::<PresencePage>::new(download);
        for count in [1, 150, 300, 512] {
            let frame = sender.pack(Some(drawing(count)))?;
            let received = host_in.read(&mut frame.as_slice()).await?.unwrap();
            if count == 150 || count == 300 {
                continue;
            }
            let update = host_out.pack(page(count as u64, received))?;
            let delivered = listener.read(&mut update.as_slice()).await?;
            assert_eq!(delivered.peers[0].view, drawing(count));
        }
    }
    Ok(())
}

#[test]
fn invalid_protobuf_cannot_inflate_a_stroke_or_supply_bad_coordinates() {
    for mut bad in [drawing(513), drawing(2), drawing(3), drawing(4), drawing(5)] {
        let LiveView::Canvas { ink, .. } = &mut bad else {
            unreachable!()
        };
        let stroke = Arc::make_mut(&mut ink[0]);
        match stroke.points.len() {
            2 => stroke.points[0].0 = f64::NAN,
            3 => stroke.nibs[0][0] = 0,
            4 => {
                stroke.nibs.pop();
            }
            5 => stroke.width = f64::INFINITY,
            _ => {}
        }
        let bytes = Some(bad).protobuf(None);
        assert!(Option::<LiveView>::from_protobuf(&bytes, None).is_err());
    }
    let many = PresencePage {
        version: 1,
        peers: vec![page(1, drawing(1)).peers.remove(0); 33],
    };
    assert!(PresencePage::from_protobuf(&many.protobuf(None), None).is_err());
}

/// Replay the same 512 samples through real framing, including LZ4 and its
/// rolling dictionary. Excludes HTTP setup, acknowledgements and network I/O.
#[tokio::test]
#[ignore = "Run with --release --ignored --nocapture to measure the local codec"]
async fn benchmark_presence() -> Result<()> {
    use std::{hint::black_box, time::Instant};
    async fn compare<T: Snapshot + std::fmt::Debug + PartialEq>(
        name: &str,
        trace: &[T],
    ) -> Result<()> {
        for (format, protocol, delta) in [
            ("JSON", Protocol::Json, false),
            ("full Protobuf", Protocol::Protobuf, false),
            ("incremental Protobuf", Protocol::Protobuf, true),
        ] {
            let mut size = 0;
            let mut times = Vec::new();
            for run in 0..=9 {
                let mut tx = Codec::new(protocol);
                let mut rx = Codec::<T>::new(protocol);
                let start = Instant::now();
                for expected in trace {
                    if !delta {
                        tx.previous = None;
                    }
                    let data = tx.pack(black_box(expected.clone()))?;
                    let actual = rx.read(&mut data.as_slice()).await?;
                    if run == 0 {
                        assert_eq!(&actual, expected);
                        size += data.len();
                    }
                    black_box(actual);
                }
                if run > 0 {
                    times.push(start.elapsed());
                }
            }
            times.sort_unstable();
            println!(
                "{name:15} {format:21} {size:6} bytes, {:5.1} B/frame, {:6.2} us encode + decode/frame",
                size as f64 / trace.len() as f64,
                times[4].as_secs_f64() * 1e6 / trace.len() as f64
            );
        }
        Ok(())
    }
    let pointer = (1..=512)
        .map(|i| {
            Some(LiveView::Canvas {
                path: "Team/Roadmap.canvas".into(),
                cursor: Some((i as f64 * 2.25, 30.5 + (i % 71) as f64 * 0.125)),
                ink: vec![],
            })
        })
        .collect::<Vec<_>>();
    let pencil = (1..=512).map(|i| Some(drawing(i))).collect::<Vec<_>>();
    for (name, trace) in [("cursor", pointer), ("Pencil", pencil)] {
        compare(&format!("{name} upload"), &trace).await?;
        let pages = trace
            .into_iter()
            .enumerate()
            .map(|(i, view)| page(i as u64 + 1, view.unwrap()))
            .collect::<Vec<_>>();
        compare(&format!("{name} download"), &pages).await?;
    }
    Ok(())
}
