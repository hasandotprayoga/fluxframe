//! `fluxframe preview`: a local scrub/play page for one composition.
//!
//! A single-threaded HTTP/1.1 server on 127.0.0.1 only. It serves a fixed
//! page, composition info and PNG frames, and reloads the composition when
//! the modification time or size of the JSON file or of any asset file of
//! the last good version (images, fonts, SVGs, audio, video) changes. Asset
//! files that the new JSON adds are watched after it loads. If a reload fails, the
//! page shows the error and keeps showing the last good version. Only `GET`
//! of four fixed routes is accepted; there is no file serving.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use fluxframe_renderer::{encode_png, SkiaCpuRenderer};

/// Largest request head read (bytes); larger requests are rejected.
const MAX_REQUEST: usize = 8 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(5);

const PAGE: &str = r#"<!doctype html>
<meta charset="utf-8">
<title>FluxFrame preview</title>
<style>
body{margin:0;background:#111;color:#ddd;font:13px system-ui,sans-serif}
#v{display:block;margin:8px auto 0;max-width:calc(100vw - 16px);max-height:calc(100vh - 96px);
   background:repeating-conic-gradient(#333 0 25%,#222 0 50%) 0 0/16px 16px}
#bar{display:flex;gap:8px;align-items:center;padding:8px}
#s{flex:1}
#e{color:#f88;white-space:pre-wrap;padding:0 8px;font-family:ui-monospace,monospace}
</style>
<img id="v" alt="frame">
<div id="bar"><button id="p">Play</button><input id="s" type="range" min="0" value="0"><span id="t"></span></div>
<div id="e"></div>
<script>
"use strict";
const v = document.getElementById("v"), s = document.getElementById("s");
const t = document.getElementById("t"), e = document.getElementById("e"), p = document.getElementById("p");
let info = null, busy = false, want = 0, playing = false, t0 = 0, f0 = 0;
function label(i) { t.textContent = `frame ${i} / ${info.frames - 1}  ·  ${(i / info.fps).toFixed(3)} s`; }
function show(i) {
  want = i; label(i);
  if (busy) return;
  busy = true;
  v.onload = v.onerror = () => {
    busy = false;
    if (want !== i) show(want); else if (playing) requestAnimationFrame(step);
  };
  v.src = `/frame?i=${i}&v=${info.version}`;
}
function step() {
  if (!playing) return;
  // Real-time playback: skip frames that render too slowly.
  const i = (f0 + Math.floor((performance.now() - t0) / 1000 * info.fps)) % info.frames;
  s.value = i; show(i);
}
async function load() {
  info = await (await fetch("/info")).json();
  s.max = info.frames - 1;
  if (+s.value > info.frames - 1) s.value = 0;
  e.textContent = info.error || "";
  show(+s.value);
}
s.oninput = () => { playing = false; p.textContent = "Play"; show(+s.value); };
p.onclick = () => {
  playing = !playing; p.textContent = playing ? "Pause" : "Play";
  if (playing) { t0 = performance.now(); f0 = +s.value; step(); }
};
setInterval(async () => {
  try {
    const x = await (await fetch("/version")).text();
    if (info && x !== String(info.version)) load();
  } catch (_) { e.textContent = "preview server stopped"; }
}, 500);
load();
</script>
"#;

struct State<'a> {
    path: &'a Path,
    load: &'a dyn Fn(&Path) -> Result<SkiaCpuRenderer, String>,
    renderer: Option<SkiaCpuRenderer>,
    /// Bumped on every reload attempt (the page polls it).
    version: u64,
    error: Option<String>,
    /// Asset files of the last good version.
    assets: Vec<PathBuf>,
    /// (mtime, size) of the composition followed by `assets`.
    stamp: Vec<Option<(SystemTime, u64)>>,
}

type Stamp = Option<(SystemTime, u64)>;

fn stamp_of(p: &Path) -> Stamp {
    std::fs::metadata(p)
        .ok()
        .and_then(|m| Some((m.modified().ok()?, m.len())))
}

/// Every asset file a scene reads.
fn asset_files(r: &SkiaCpuRenderer) -> Vec<PathBuf> {
    let s = r.scene();
    let mut v: Vec<PathBuf> = s
        .images
        .iter()
        .map(|a| a.path.clone())
        .chain(s.fonts.iter().map(|a| a.path.clone()))
        .chain(s.svgs.iter().map(|a| a.path.clone()))
        .chain(s.audio.iter().map(|a| a.path.clone()))
        .chain(s.videos.iter().map(|a| a.path.clone()))
        .collect();
    v.sort();
    v.dedup();
    v
}

impl State<'_> {
    fn stamps(&self) -> Vec<Stamp> {
        std::iter::once(self.path)
            .chain(self.assets.iter().map(PathBuf::as_path))
            .map(stamp_of)
            .collect()
    }

    /// Reload if any watched file's (mtime, size) changed since the last attempt.
    fn refresh(&mut self) {
        let stamp = self.stamps();
        if stamp[0].is_some() && stamp == self.stamp {
            return;
        }
        self.version += 1;
        match (self.load)(self.path) {
            Ok(r) => {
                self.assets = asset_files(&r);
                self.renderer = Some(r);
                self.error = None;
                // Watch the new asset list from now on.
                self.stamp = self.stamps();
            }
            Err(e) => {
                self.error = Some(e);
                self.stamp = stamp;
            }
        }
    }

    fn info(&self) -> String {
        let mut o = serde_json::json!({"version": self.version, "error": self.error});
        if let Some(r) = &self.renderer {
            let s = r.scene();
            o["width"] = s.size.width().into();
            o["height"] = s.size.height().into();
            o["fps"] = s.fps.into();
            o["frames"] = s.frame_count.into();
            o["duration"] = s.duration.into();
        } else {
            o["frames"] = 1.into();
            o["fps"] = 1.into();
        }
        o.to_string()
    }

    fn frame_png(&mut self, i: u32) -> Result<Vec<u8>, (u16, String)> {
        let r = self
            .renderer
            .as_mut()
            .ok_or((503, "no valid composition loaded".to_string()))?;
        let n = r.scene().frame_count;
        if i >= n {
            return Err((404, format!("frame {i} out of range 0..{n}")));
        }
        let size = r.scene().size;
        let mut buf = vec![0u8; size.rgba_byte_len()];
        r.render_frame(i, &mut buf)
            .map_err(|e| (500, e.to_string()))?;
        encode_png(size, &buf).map_err(|e| (500, e.to_string()))
    }
}

/// Serve until the process is stopped. `port` 0 picks a free port; the URL
/// is printed to stderr.
pub(crate) fn serve(
    path: &Path,
    port: u16,
    load: &dyn Fn(&Path) -> Result<SkiaCpuRenderer, String>,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let port = listener.local_addr()?.port();
    let mut state = State {
        path,
        load,
        renderer: None,
        version: 0,
        error: None,
        assets: Vec::new(),
        stamp: Vec::new(),
    };
    state.refresh();
    if let Some(e) = &state.error {
        eprintln!("warning: {e}");
    }
    eprintln!("preview: http://127.0.0.1:{port}/ (Ctrl-C to stop)");
    let hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        // A failed connection only affects that request.
        let _ = handle(&mut stream, &mut state, &hosts);
    }
    Ok(())
}

fn handle(stream: &mut TcpStream, state: &mut State, hosts: &[String]) -> std::io::Result<()> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let Some(head) = read_head(stream)? else {
        return respond(stream, 400, "text/plain", b"bad request");
    };
    let mut lines = head.split("\r\n");
    let request = lines.next().unwrap_or_default();
    let mut parts = request.split(' ');
    let (method, target) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    // DNS-rebinding guard: only our own origin may talk to the server.
    let host_ok = lines.any(|l| {
        l.split_once(':').is_some_and(|(k, v)| {
            k.eq_ignore_ascii_case("host") && hosts.iter().any(|h| h == v.trim())
        })
    });
    if !host_ok {
        return respond(stream, 403, "text/plain", b"forbidden host");
    }
    if method != "GET" {
        return respond(stream, 405, "text/plain", b"only GET");
    }
    let (route, query) = target.split_once('?').unwrap_or((target, ""));
    match route {
        "/" => respond(stream, 200, "text/html; charset=utf-8", PAGE.as_bytes()),
        "/version" => {
            state.refresh();
            respond(
                stream,
                200,
                "text/plain",
                state.version.to_string().as_bytes(),
            )
        }
        "/info" => {
            state.refresh();
            respond(stream, 200, "application/json", state.info().as_bytes())
        }
        "/frame" => {
            let index = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("i="))
                .and_then(|v| v.parse::<u32>().ok());
            match index.map(|i| state.frame_png(i)) {
                Some(Ok(png)) => respond(stream, 200, "image/png", &png),
                Some(Err((code, msg))) => respond(stream, code, "text/plain", msg.as_bytes()),
                None => respond(stream, 400, "text/plain", b"expected /frame?i=N"),
            }
        }
        _ => respond(stream, 404, "text/plain", b"not found"),
    }
}

/// Read up to the end of the request head; `None` if it is too large or
/// not UTF-8.
fn read_head(stream: &mut TcpStream) -> std::io::Result<Option<String>> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        let n = stream.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
        if buf.len() > MAX_REQUEST {
            return Ok(None);
        }
    }
    Ok(String::from_utf8(buf).ok())
}

fn respond(stream: &mut TcpStream, code: u16, kind: &str, body: &[u8]) -> std::io::Result<()> {
    let reason = match code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}
