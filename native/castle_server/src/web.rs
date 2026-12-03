use super::*;
pub fn asset(path: &str) -> Option<Response<HttpBody>> {
    let (kind, bytes): (&str, &'static [u8]) = match path {
        "/" => (
            "text/html; charset=utf-8",
            include_bytes!("../web/index.html"),
        ),
        "/castle.css" => ("text/css", include_bytes!("../web/castle.css")),
        "/castle.js" => ("text/javascript", include_bytes!("../web/castle.js")),
        "/replica.js" => ("text/javascript", include_bytes!("../web/replica.js")),
        "/manifest.webmanifest" => (
            "application/manifest+json",
            include_bytes!("../web/manifest.webmanifest"),
        ),
        "/castle-192.png" => ("image/png", include_bytes!("../web/castle-192.png")),
        "/castle-512.png" => ("image/png", include_bytes!("../web/castle-512.png")),
        "/sw.js" => ("text/javascript", include_bytes!("../web/sw.js")),
        _ => return None,
    };
    Some(Response::builder().header("content-type",kind)
        .header("content-security-policy","default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'")
        .header("x-content-type-options","nosniff")
        .header("cache-control","no-cache").body(full(Bytes::from_static(bytes))).unwrap())
}
