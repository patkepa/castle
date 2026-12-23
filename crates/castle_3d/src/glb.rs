//! Bounded GLB 2.0 subset. Resolve only buffer views in the embedded BIN chunk.
use super::{MAX_INDICES, MAX_VERTICES, Model, Vertex};
use anyhow::{Context, Result, ensure};
use euclid::default::{Rotation3D, Transform3D, Vector3D};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

type Matrix = Transform3D<f32>;

fn number(v: &Value) -> Result<usize> {
    Ok(v.as_u64()
        .context("Missing GLB index or size")?
        .try_into()?)
}

fn offset(v: &Value) -> Result<usize> {
    if v.is_null() { Ok(0) } else { number(v) }
}

fn floats<const N: usize>(v: &Value, mut default: [f32; N]) -> Result<[f32; N]> {
    if !v.is_null() {
        let values = v.as_array().context("Expected vector")?;
        ensure!(values.len() == N, "Wrong vector length");
        for (out, value) in default.iter_mut().zip(values) {
            *out = value.as_f64().context("Invalid component")? as f32;
            ensure!(out.is_finite(), "Invalid vector");
        }
    }
    Ok(default)
}

fn transform(node: &Value) -> Result<Matrix> {
    if !node["matrix"].is_null() {
        return Ok(Matrix::from_array(floats(&node["matrix"], [0.; 16])?));
    }
    let [x, y, z] = floats(&node["scale"], [1.; 3])?;
    let [a, b, c, d] = floats(&node["rotation"], [0., 0., 0., 1.])?;
    Ok(Matrix::scale(x, y, z)
        .then(&Rotation3D::quaternion(a, b, c, d).to_transform())
        .then_translate(floats(&node["translation"], [0.; 3])?.into()))
}

fn word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

pub(super) fn decode(bytes: &[u8]) -> Result<Model> {
    ensure!(
        bytes.len() >= 28
            && bytes.starts_with(b"glTF\x02\0\0\0")
            && word(&bytes[8..]) as usize == bytes.len()
            && &bytes[16..20] == b"JSON",
        "Invalid GLB header"
    );
    let end = 20 + word(&bytes[12..]) as usize;
    ensure!(
        end <= 4 * 1024 * 1024 && end + 8 <= bytes.len() && &bytes[end + 4..end + 8] == b"BIN\0",
        "Expected embedded mesh data"
    );
    let json: Value = serde_json::from_slice(&bytes[20..end])?;
    let bin = bytes[end + 8..]
        .get(..word(&bytes[end..]) as usize)
        .context("Truncated mesh data")?;
    ensure!(
        json["asset"]["version"] == "2.0" && json["buffers"][0]["uri"].is_null(),
        "Expected self-contained GLB 2.0"
    );
    let mut scene = Loader {
        json: &json,
        bin,
        model: Model::default(),
        textures: HashMap::new(),
        pixels: 0,
    };
    let roots = json["scenes"][offset(&json["scene"])?]["nodes"]
        .as_array()
        .context("Missing scene")?;
    let mut stack = Vec::new();
    for root in roots {
        stack.push((number(root)?, Matrix::identity()));
    }
    let mut seen = HashSet::new();
    while let Some((id, parent)) = stack.pop() {
        ensure!(
            seen.insert(id) && seen.len() <= 65536,
            "Invalid or oversized scene graph"
        );
        let node = &json["nodes"][id];
        let world = transform(node)?.then(&parent);
        if let Some(children) = node["children"].as_array() {
            for child in children {
                stack.push((number(child)?, world));
            }
        }
        if !node["mesh"].is_null() {
            for primitive in json["meshes"][number(&node["mesh"])?]["primitives"]
                .as_array()
                .context("Missing mesh")?
            {
                scene.primitive(primitive, world)?;
            }
        }
    }
    Ok(scene.model)
}

struct Loader<'a> {
    json: &'a Value,
    bin: &'a [u8],
    model: Model,
    textures: HashMap<usize, usize>,
    pixels: u64,
}

struct Accessor<'a> {
    bytes: &'a [u8],
    count: usize,
    stride: usize,
    width: usize,
}

impl Accessor<'_> {
    fn uint(&self, i: usize, k: usize) -> u32 {
        let bytes = &self.bytes[i * self.stride + k * self.width..];
        match self.width {
            1 => bytes[0] as u32,
            2 => u16::from_le_bytes([bytes[0], bytes[1]]) as u32,
            _ => word(bytes),
        }
    }
    fn vector<const N: usize>(&self, i: usize) -> Result<[f32; N]> {
        let v = std::array::from_fn(|k| match self.width {
            1 => self.uint(i, k) as f32 / 255.,
            2 => self.uint(i, k) as f32 / 65535.,
            _ => f32::from_bits(self.uint(i, k)),
        });
        ensure!(v.iter().all(|x| x.is_finite()), "Non-finite model data");
        Ok(v)
    }
}

impl<'a> Loader<'a> {
    fn view(&self, view: &Value) -> Result<&'a [u8]> {
        ensure!(number(&view["buffer"])? == 0, "External buffer");
        let start = offset(&view["byteOffset"])?;
        let len = number(&view["byteLength"])?;
        self.bin
            .get(start..)
            .and_then(|b| b.get(..len))
            .context("Invalid buffer view")
    }

    fn accessor(&self, id: &Value, kind: &str, components: usize) -> Result<Accessor<'a>> {
        let a = &self.json["accessors"][number(id)?];
        ensure!(
            a["type"] == kind && a["sparse"].is_null(),
            "Unsupported accessor"
        );
        let width = match number(&a["componentType"])? {
            5121 => 1,
            5123 => 2,
            5125 if components == 1 => 4,
            5126 if components > 1 => 4,
            _ => anyhow::bail!("Unsupported component type"),
        };
        let view = &self.json["bufferViews"][number(&a["bufferView"])?];
        let bytes = self
            .view(view)?
            .get(offset(&a["byteOffset"])?..)
            .context("Invalid accessor offset")?;
        let count = number(&a["count"])?;
        let size = width * components;
        let stride = if view["byteStride"].is_null() {
            size
        } else {
            number(&view["byteStride"])?
        };
        ensure!(
            (size..=252).contains(&stride)
                && (1..=MAX_INDICES).contains(&count)
                && (count - 1) * stride + size <= bytes.len(),
            "Invalid accessor range"
        );
        Ok(Accessor {
            bytes,
            count,
            stride,
            width,
        })
    }

    fn texture(&mut self, texture: &Value) -> Result<Option<usize>> {
        if texture.is_null() {
            return Ok(None);
        }
        let source = number(&self.json["textures"][number(&texture["index"])?]["source"])?;
        if let Some(&index) = self.textures.get(&source) {
            return Ok(Some(index));
        }
        let view = number(&self.json["images"][source]["bufferView"])
            .context("Embed textures in the GLB")?;
        let bytes = self.view(&self.json["bufferViews"][view])?;
        let reader = || image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format();
        let (w, h) = reader()?.into_dimensions()?;
        ensure!(
            (1..=4096).contains(&w) && (1..=4096).contains(&h),
            "Texture exceeds 4096 px"
        );
        self.pixels += u64::from(w) * u64::from(h);
        ensure!(
            self.pixels <= 32 * 1024 * 1024 && self.textures.len() < 256,
            "Too many textures"
        );
        let index = self.model.textures.len();
        self.model.textures.push(reader()?.decode()?.into_rgba8());
        self.textures.insert(source, index);
        Ok(Some(index))
    }

    fn primitive(&mut self, p: &Value, world: Matrix) -> Result<()> {
        ensure!(
            p["mode"].is_null() || p["mode"] == 4,
            "Expected triangle meshes"
        );
        let attrs = &p["attributes"];
        let pos = self.accessor(&attrs["POSITION"], "VEC3", 3)?;
        let normal = (!attrs["NORMAL"].is_null())
            .then(|| self.accessor(&attrs["NORMAL"], "VEC3", 3))
            .transpose()?;
        let uv = (!attrs["TEXCOORD_0"].is_null())
            .then(|| self.accessor(&attrs["TEXCOORD_0"], "VEC2", 2))
            .transpose()?;
        ensure!(
            normal.as_ref().is_none_or(|a| a.count == pos.count)
                && uv.as_ref().is_none_or(|a| a.count == pos.count),
            "Attribute length mismatch"
        );
        let material = if p["material"].is_null() {
            &Value::Null
        } else {
            &self.json["materials"][number(&p["material"])?]["pbrMetallicRoughness"]
        };
        let color = floats(&material["baseColorFactor"], [1.; 4])?;
        let texture = self.texture(&material["baseColorTexture"])?;
        let base = self.model.vertices.len();
        ensure!(
            base + pos.count <= MAX_VERTICES && self.model.parts.len() < 4096,
            "Model too complex"
        );
        let inverse = world.inverse();
        for i in 0..pos.count {
            let position = world
                .transform_point3d(pos.vector::<3>(i)?.into())
                .context("Invalid transform")?
                .to_array();
            ensure!(position.iter().all(|v| v.is_finite()), "Invalid position");
            let normal = if let (Some(n), Some(m)) = (&normal, inverse) {
                let v = Vector3D::from(n.vector::<3>(i)?);
                [
                    v.dot([m.m11, m.m12, m.m13].into()),
                    v.dot([m.m21, m.m22, m.m23].into()),
                    v.dot([m.m31, m.m32, m.m33].into()),
                ]
            } else {
                [0.; 3]
            };
            let uv = uv
                .as_ref()
                .map(|a| a.vector(i))
                .transpose()?
                .unwrap_or_default();
            self.model.vertices.push(Vertex {
                position,
                normal,
                uv,
                color,
            });
        }
        let indices = (!p["indices"].is_null())
            .then(|| self.accessor(&p["indices"], "SCALAR", 1))
            .transpose()?;
        let count = indices.as_ref().map_or(pos.count, |a| a.count);
        let start = self.model.indices.len();
        ensure!(
            count.is_multiple_of(3) && start + count <= MAX_INDICES,
            "Invalid triangle count"
        );
        for i in 0..count {
            let index = indices.as_ref().map_or(i, |a| a.uint(i, 0) as usize);
            ensure!(index < pos.count, "Invalid triangle index");
            self.model.indices.push((base + index) as u32);
        }
        self.model
            .parts
            .push((start as u32..(start + count) as u32, texture));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(index: u16, cyclic: bool) -> Vec<u8> {
        let mut bin = Vec::new();
        for x in [-1f32, -1., 0., 1., -1., 0., 0., 1., 0.] {
            bin.extend(x.to_le_bytes());
        }
        for i in [0u16, 1, index, 0] {
            bin.extend(i.to_le_bytes());
        }
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        bin.extend(png.get_ref());
        bin.resize(bin.len().next_multiple_of(4), 0);
        let mut json = serde_json::to_vec(&json!({
            "asset":{"version":"2.0"},"buffers":[{"byteLength":bin.len()}],
            "scenes":[{"nodes":[0]}],
            "nodes":[{"translation":[5,0,0],"children":[1]},{"mesh":0,"children":if cyclic {vec![0]} else {vec![]}}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1,"material":0}]}],
            "materials":[{"pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
            "textures":[{"source":0}],"images":[{"bufferView":2,"mimeType":"image/png"}],
            "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":6},{"buffer":0,"byteOffset":44,"byteLength":png.get_ref().len()}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"},{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}]
        })).unwrap();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut bytes = b"glTF\x02\0\0\0".to_vec();
        bytes.extend(((28 + bin.len() + json.len()) as u32).to_le_bytes());
        for (tag, chunk) in [(b"JSON", json), (b"BIN\0", bin)] {
            bytes.extend((chunk.len() as u32).to_le_bytes());
            bytes.extend(tag);
            bytes.extend(chunk);
        }
        bytes
    }

    #[test]
    fn embedded_texture_and_hierarchy_survive_rotation_and_zoom() {
        let model = Model::decode("glb", &fixture(2, false)).unwrap();
        assert_eq!(model.bounds().unwrap().0, [5., 0., 0.]);
        let view = crate::Orbit::default();
        let draw = |camera| model.software_frame(camera, 233, 192).unwrap();
        let frame = draw(view);
        let red_pixels = |pixels: &[u8]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[2] > 80 && p[0] == 0 && p[3] == 255)
                .count()
        };
        assert!(red_pixels(&frame) > 1000);
        assert!(red_pixels(&draw(view.adjusted(0., 0., 1.5))) > red_pixels(&frame));
        assert_ne!(frame, draw(view.adjusted(1.7, 0., 1.)));
    }

    #[test]
    fn rejects_bad_indices_cycles_and_truncation() {
        for bytes in [fixture(3, false), fixture(2, true)] {
            assert!(Model::decode("glb", &bytes).is_err());
        }
        let bytes = fixture(2, false);
        for end in 0..bytes.len() {
            assert!(Model::decode("glb", &bytes[..end]).is_err());
        }
    }
}
