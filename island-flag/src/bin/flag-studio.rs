//! A local, offline UI. All player files are chosen in the browser and passed
//! as bytes. No filesystem routes or write endpoints are exposed.
use clap::Parser;
use motu_flag::{MAX_BUNDLE, run_command};
use std::{
    error::Error,
    io::{self, Read},
    process::Command,
};
use tiny_http::{Header, Method, Request, Response, Server};

#[derive(Parser)]
#[command(about = "Open the local flag designer. Press Ctrl-C to stop the studio.")]
struct Options {
    /// Print the local address without opening a browser.
    #[arg(long)]
    no_open: bool,
    /// Local port (zero chooses a free port).
    #[arg(long, default_value_t = 0)]
    port: u16,
}

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let options = Options::parse();
    let server = Server::http(("127.0.0.1", options.port))?;
    let host = server.server_addr().to_string();
    let mut token = [0; 16];
    getrandom::fill(&mut token).map_err(|e| io::Error::other(e.to_string()))?;
    let root = format!("/{:#034x}/", u128::from_le_bytes(token));
    let url = format!("http://{host}{root}");
    println!("Flag Studio  {url}");
    if !options.no_open {
        open_browser(&url);
    }
    for mut req in server.incoming_requests() {
        let (status, mime, body) = route(&mut req, &host, &root);
        let mut response = Response::from_data(body).with_status_code(status);
        for (key, value) in [
            ("Content-Type", mime),
            ("Cache-Control", "no-store"),
            ("Referrer-Policy", "no-referrer"),
            ("X-Content-Type-Options", "nosniff"),
            (
                "Content-Security-Policy",
                "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' blob: data:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'",
            ),
        ] {
            response.add_header(Header::from_bytes(key, value).expect("static HTTP headers"));
        }
        // Changing a slider may cancel an outstanding preview.
        let _ = req.respond(response);
    }
    Ok(())
}

fn open_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    };
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mut command = Command::new("xdg-open");
    if !command.arg(url).status().is_ok_and(|s| s.success()) {
        eprintln!("Open the address above in a browser to use Flag Studio.");
    }
}

type Reply = (u16, &'static str, Vec<u8>);

fn route(req: &mut Request, host: &str, root: &str) -> Reply {
    let header = |name: &'static str| {
        req.headers()
            .iter()
            .find(|h| h.field.equiv(name))
            .map(|h| h.value.as_str())
    };
    if header("Host") != Some(host) || !req.url().starts_with(root) {
        return error(404, "Unknown studio address");
    }
    let path = &req.url()[root.len()..];
    match (req.method(), path) {
        (&Method::Get, "") => asset(
            "text/html; charset=utf-8",
            include_bytes!("../../studio/index.html"),
        ),
        (&Method::Get, "style.css") => asset("text/css", include_bytes!("../../studio/style.css")),
        (&Method::Get, "app.js") => asset("text/javascript", include_bytes!("../../studio/app.js")),
        (&Method::Get, "controls.js") => asset(
            "text/javascript",
            include_bytes!("../../studio/controls.js"),
        ),
        (&Method::Get, "layers.js") => {
            asset("text/javascript", include_bytes!("../../studio/layers.js"))
        }
        (&Method::Get, "designer.js") => asset(
            "text/javascript",
            include_bytes!("../../studio/designer.js"),
        ),
        (&Method::Post, "api") => {
            if header("Origin") != Some(format!("http://{host}").as_str())
                || header("Content-Type").and_then(|s| s.split(';').next())
                    != Some("application/json")
            {
                return error(403, "Use the local Flag Studio page");
            }
            api(req)
        }
        _ => error(404, "Unknown studio route"),
    }
}

fn asset(mime: &'static str, data: &[u8]) -> Reply {
    (200, mime, data.to_vec())
}

fn error(status: u16, message: &str) -> Reply {
    (
        status,
        "application/json",
        serde_json::json!({"error":message})
            .to_string()
            .into_bytes(),
    )
}

fn api(req: &mut Request) -> Reply {
    if req.body_length().is_some_and(|n| n > MAX_BUNDLE) {
        return error(413, "Design exceeds 16 MiB");
    }
    let mut body = vec![];
    if req
        .as_reader()
        .take(MAX_BUNDLE as u64 + 1)
        .read_to_end(&mut body)
        .is_err()
    {
        return error(400, "Could not read design");
    }
    match run_command(&body, &[]) {
        Ok(bytes) => {
            let mime = if bytes.starts_with(b"<svg") {
                "image/svg+xml"
            } else if bytes.starts_with(b"\x89PNG") {
                "image/png"
            } else {
                "application/json"
            };
            (200, mime, bytes)
        }
        Err(e) => error(422, &e.to_string()),
    }
}
