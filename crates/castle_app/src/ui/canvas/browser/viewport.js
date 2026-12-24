// Report only viewport geometry. No page contents or ink crosses this bridge.
(() => {
    if (window !== window.top) return;
    let pending = false;
    const report = () => {
        pending = false;
        const viewport = window.visualViewport;
        window.ipc.postMessage(JSON.stringify([
            viewport?.pageLeft ?? window.scrollX,
            viewport?.pageTop ?? window.scrollY,
            viewport?.width ?? window.innerWidth,
            viewport?.height ?? window.innerHeight
        ]));
    };
    const update = () => {
        if (!pending) {
            pending = true;
            requestAnimationFrame(report);
        }
    };
    for (const event of ["pageshow", "resize", "scroll", "popstate", "hashchange"]) {
        window.addEventListener(event, update, {passive: true});
    }
    window.visualViewport?.addEventListener("scroll", update, {passive: true});
    window.visualViewport?.addEventListener("resize", update, {passive: true});
    window.addEventListener("DOMContentLoaded", report, {once: true});
})();
