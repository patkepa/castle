(() => {
    const channel = window.webkit.messageHandlers.castleYouTubePlayback;
    let active = false;
    let readyPlayer;
    let autoPlayAttempted = false;

    window.castlePlayWhenReady = () => {
        if (readyPlayer && window.castleVideoVisible && !autoPlayAttempted) {
            autoPlayAttempted = true;
            readyPlayer.playVideo();
        }
    };

    function report(event, player) {
        const duration = player.getDuration();
        const position = player.getCurrentTime();
        if (Number.isFinite(position) && position >= 0 && Number.isFinite(duration) && duration > 0) {
            channel.postMessage({ event, position, duration });
        } else if (event === "ended") {
            channel.postMessage({ event });
        }
    }

    window.onYouTubeIframeAPIReady = () => {
        const player = new YT.Player("castle-video", {
            events: {
                onReady: ({ target }) => {
                    readyPlayer = target;
                    channel.postMessage({ event: "ready" });
                    window.castlePlayWhenReady();
                },
                onError: () => channel.postMessage({ event: "error" }),
                onStateChange: ({ target, data }) => {
                    if (data === YT.PlayerState.PLAYING) {
                        autoPlayAttempted = true;
                        active = true;
                        report("progress", target);
                    } else if (data === YT.PlayerState.PAUSED && active) {
                        report("progress", target);
                    } else if (data === YT.PlayerState.ENDED) {
                        active = false;
                        report("ended", target);
                    }
                },
            },
        });
        window.setInterval(() => {
            if (active) report("progress", player);
        }, 1000);
    };

    const script = document.createElement("script");
    script.src = "https://www.youtube.com/iframe_api";
    script.addEventListener("error", () => channel.postMessage({ event: "error" }), { once: true });
    document.head.appendChild(script);
})();
