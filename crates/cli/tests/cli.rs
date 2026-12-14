//! CLI integration tests (PRD §9). Require `ffmpeg` and `ffprobe` on PATH.

use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant},
};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_fluxframe")
}

fn examples() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

fn tempdir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("fluxframe-cli-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("mkdir");
    d
}

fn run(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(bin())
        .args(args)
        .output()
        .expect("run fluxframe")
}

macro_rules! args {
    ($($a:expr),* $(,)?) => { &[$(std::ffi::OsStr::new($a)),*] };
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// Directory contains exactly `names` (no temp/partial files left behind).
fn assert_dir_contents(dir: &Path, names: &[&str]) {
    let mut found: Vec<String> = std::fs::read_dir(dir)
        .expect("read_dir")
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect();
    found.sort();
    let mut want: Vec<String> = names.iter().map(|s| s.to_string()).collect();
    want.sort();
    assert_eq!(found, want, "unexpected files in {}", dir.display());
}

fn ffprobe_json(path: &Path) -> serde_json::Value {
    let o = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_packets",
            "-show_entries",
            "stream=codec_name,width,height,nb_read_packets:format=duration",
            "-of",
            "json",
        ])
        .arg(path)
        .output()
        .expect("ffprobe must be installed for CLI integration tests");
    assert!(
        o.status.success(),
        "ffprobe failed: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    serde_json::from_slice(&o.stdout).expect("ffprobe json")
}

#[test]
fn renders_integration_fixture_to_valid_mp4() {
    let dir = tempdir("render");
    let out = dir.join("out.mp4");
    let stats = dir.join("stats.json");
    let comp = examples().join("m1_integration.json");
    let o = run(args!["render", &comp, "-o", &out, "--stats-json", &stats]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    let p = ffprobe_json(&out);
    let s = &p["streams"][0];
    assert_eq!(s["codec_name"], "h264");
    assert_eq!(
        (s["width"].as_u64(), s["height"].as_u64()),
        (Some(320), Some(240))
    );
    assert_eq!(s["nb_read_packets"], "60");
    let dur: f64 = p["format"]["duration"]
        .as_str()
        .and_then(|d| d.parse().ok())
        .expect("duration");
    assert!((dur - 2.0).abs() <= 1.0 / 30.0, "duration {dur}");
    let st: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&stats).expect("stats")).expect("json");
    assert_eq!(st["frames"], 60);
    assert_eq!(st["probe"]["color_primaries"], "bt709");
    assert_dir_contents(&dir, &["out.mp4", "stats.json"]);
}

#[test]
fn encoded_colors_match_rendered_colors() {
    // Solid purple frame survives RGB -> BT.709 YUV -> RGB within a small tolerance.
    let dir = tempdir("color");
    let comp = dir.join("solid.json");
    std::fs::write(&comp, r##"{"version":1,"width":64,"height":64,"fps":30,"duration":0.2,"background":"#7C3AED","layers":[]}"##).expect("write");
    let out = dir.join("solid.mp4");
    let o = run(args!["render", &comp, "-o", &out]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    let d = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&out)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .output()
        .expect("ffmpeg");
    assert!(d.status.success());
    let c = &d.stdout[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 3];
    for (got, want) in c.iter().zip([0x7C_u8, 0x3A, 0xED]) {
        assert!(got.abs_diff(want) <= 3, "decoded {c:?} vs #7C3AED");
    }
}

#[test]
fn frame_png_is_deterministic() {
    let dir = tempdir("frame");
    let comp = examples().join("m1_integration.json");
    for name in ["a.png", "b.png"] {
        let o = run(args![
            "frame",
            &comp,
            "--frame",
            "30",
            "-o",
            &dir.join(name)
        ]);
        assert_eq!(code(&o), 0, "{}", stderr(&o));
    }
    let a = std::fs::read(dir.join("a.png")).expect("a");
    assert_eq!(a, std::fs::read(dir.join("b.png")).expect("b"));
    let o = run(args![
        "frame",
        &comp,
        "--frame",
        "60",
        "-o",
        &dir.join("c.png")
    ]);
    assert_eq!(code(&o), 2, "out-of-range frame");
    assert_dir_contents(&dir, &["a.png", "b.png"]);
}

#[test]
fn validate_reports_success_and_errors() {
    let o = run(args!["validate", &examples().join("m1_integration.json")]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert!(String::from_utf8_lossy(&o.stdout).contains("60 frames"));

    let dir = tempdir("validate");
    let bad = dir.join("bad.json");
    std::fs::write(
        &bad,
        r##"{"version":1,"width":320,"height":240,"fps":30,"duration":2,"background":"#000000",
        "layers":[{"id":"r","type":"rect","width":10,"height":10,"color":"#fff","opacity":2}]}"##,
    )
    .expect("write");
    let o = run(args!["validate", &bad]);
    assert_eq!(code(&o), 2);
    let e = stderr(&o);
    assert!(
        e.contains("$.layers[0].color") && e.contains("$.layers[0].opacity"),
        "{e}"
    );
}

/// Composition in `dir` with one image layer pointing at `src`.
fn image_comp(dir: &Path, src: &str, width: u32) -> PathBuf {
    let p = dir.join("comp.json");
    std::fs::write(&p, format!(r##"{{"version":1,"width":{width},"height":240,"fps":30,"duration":1,"background":"#000000",
        "assets":{{"img":{{"type":"image","src":"{src}"}}}},
        "layers":[{{"id":"i","type":"image","asset":"img","width":10,"height":10}}]}}"##)).expect("write");
    p
}

#[test]
fn failures_exit_nonzero_without_artifacts() {
    // Invalid JSON -> 2
    let dir = tempdir("invalid-json");
    let comp = dir.join("comp.json");
    std::fs::write(&comp, "{ nope").expect("write");
    let o = run(args!["render", &comp, "-o", &dir.join("o.mp4")]);
    assert_eq!(code(&o), 2, "{}", stderr(&o));
    assert_dir_contents(&dir, &["comp.json"]);

    // Missing image -> 3
    let dir = tempdir("missing-image");
    let comp = image_comp(&dir, "nope.png", 320);
    let o = run(args!["render", &comp, "-o", &dir.join("o.mp4")]);
    assert_eq!(code(&o), 3, "{}", stderr(&o));
    assert!(stderr(&o).contains("$.assets.img.src"));
    assert_dir_contents(&dir, &["comp.json"]);

    // Path traversal -> 3
    let dir = tempdir("traversal");
    let comp = image_comp(&dir, "../../../../etc/hosts", 320);
    let o = run(args!["validate", &comp]);
    assert_eq!(code(&o), 3, "{}", stderr(&o));

    // Odd dimensions for MP4 -> 2
    let dir = tempdir("odd");
    std::fs::copy(
        examples().join("assets/images/logo.png"),
        dir.join("logo.png"),
    )
    .expect("copy");
    let comp = image_comp(&dir, "logo.png", 321);
    let o = run(args!["render", &comp, "-o", &dir.join("o.mp4")]);
    assert_eq!(code(&o), 2, "{}", stderr(&o));
    assert!(stderr(&o).contains("even dimensions"));

    // Out-of-range workers -> 2
    for w in ["0", "65"] {
        let o = run(args![
            "render",
            &examples().join("m1_integration.json"),
            "-o",
            &dir.join("o.mp4"),
            "--workers",
            w
        ]);
        assert_eq!(code(&o), 2, "{}", stderr(&o));
    }
    assert_dir_contents(&dir, &["comp.json", "logo.png"]);
}

#[test]
fn missing_ffmpeg_exits_5() {
    let dir = tempdir("no-ffmpeg");
    let o = run(args![
        "render",
        &examples().join("m1_integration.json"),
        "-o",
        &dir.join("o.mp4"),
        "--ffmpeg-path",
        "/nonexistent/ffmpeg"
    ]);
    assert_eq!(code(&o), 5, "{}", stderr(&o));
    assert!(stderr(&o).contains("cannot start ffmpeg"));
    assert_dir_contents(&dir, &[]);
}

#[cfg(unix)]
#[test]
fn encoder_failure_exits_5_and_cleans_up() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir("encoder-fail");
    let tools = tempdir("encoder-fail-tools");
    let fake = tools.join("ffmpeg");
    std::fs::write(
        &fake,
        "#!/bin/sh\necho 'simulated encoder failure' >&2\nexit 1\n",
    )
    .expect("write");
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let o = run(args![
        "render",
        &examples().join("m1_integration.json"),
        "-o",
        &dir.join("o.mp4"),
        "--ffmpeg-path",
        &fake
    ]);
    assert_eq!(code(&o), 5, "{}", stderr(&o));
    assert!(
        stderr(&o).contains("simulated encoder failure"),
        "{}",
        stderr(&o)
    );
    assert_dir_contents(&dir, &[]);
}

#[test]
fn existing_output_requires_force() {
    let dir = tempdir("exists");
    let out = dir.join("o.mp4");
    std::fs::write(&out, b"keep me").expect("write");
    let comp = examples().join("m1_integration.json");
    let o = run(args!["render", &comp, "-o", &out]);
    assert_eq!(code(&o), 1, "{}", stderr(&o));
    assert_eq!(std::fs::read(&out).expect("read"), b"keep me");
    let o = run(args!["render", &comp, "-o", &out, "--force"]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert_ne!(std::fs::read(&out).expect("read"), b"keep me");
    assert_dir_contents(&dir, &["o.mp4"]);
}

#[cfg(unix)]
#[test]
fn sigint_cancels_and_removes_partial_output() {
    sigint_case("1");
}

#[test]
fn sigint_cancels_parallel_render() {
    sigint_case("4");
}

fn sigint_case(workers: &str) {
    let dir = tempdir(&format!("sigint-w{workers}"));
    let comp = dir.join("long.json");
    // Long enough (1080x1920, 60 s @ 60 fps) to still be running when interrupted.
    std::fs::write(&comp, r##"{"version":1,"width":1080,"height":1920,"fps":60,"duration":60,"background":"#202020",
        "layers":[{"id":"r","type":"rect","y":100,"width":200,"height":200,"color":"#ff0000",
        "animations":[{"property":"x","keyframes":[{"time":0,"value":0},{"time":60,"value":800}]}]}]}"##).expect("write");
    let out = dir.join("o.mp4");
    let child = Command::new(bin())
        .arg("render")
        .arg(&comp)
        .arg("-o")
        .arg(&out)
        .args(["--workers", workers])
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn");
    // Wait until FFmpeg has created the partial file, then interrupt.
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(20) {
        let partial = std::fs::read_dir(&dir)
            .expect("ls")
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().ends_with(".partial"));
        if partial {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(300));
    let k = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("kill");
    assert!(k.success());
    let o = child.wait_with_output().expect("wait");
    assert_eq!(code(&o), 130, "{}", stderr(&o));
    assert_dir_contents(&dir, &["long.json"]);
}

#[test]
fn workers_n_output_is_byte_identical_to_serial() {
    let dir = tempdir("workers-equal");
    let mut bytes = Vec::new();
    for w in ["1", "4"] {
        let out = dir.join(format!("w{w}.mp4"));
        let stats = dir.join(format!("w{w}.json"));
        let o = run(args![
            "render",
            &examples().join("m1_integration.json"),
            "-o",
            &out,
            "--workers",
            w,
            "--stats-json",
            &stats
        ]);
        assert_eq!(code(&o), 0, "{}", stderr(&o));
        let st: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&stats).expect("stats")).expect("json");
        assert_eq!(st["workers"].as_u64(), Some(w.parse().expect("n")));
        assert!(st["peak_in_flight_frames"].as_u64() <= st["max_in_flight_frames"].as_u64());
        bytes.push(std::fs::read(&out).expect("mp4"));
    }
    // Same frames in the same order into a deterministic x264 → same file.
    assert!(bytes[0] == bytes[1], "workers=4 MP4 differs from workers=1");
}

// ---------------------------------------------------------------- audio (P1)

/// 16-bit PCM WAV: `f(t)` per channel sample at `rate` Hz for `secs` seconds.
fn write_wav(path: &Path, rate: u32, channels: u16, secs: f64, f: impl Fn(f64) -> f64) {
    let n = (secs * f64::from(rate)).round() as u32;
    let data_len = n * u32::from(channels) * 2;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
    b.extend_from_slice(&(channels * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..n {
        let v = (f(f64::from(i) / f64::from(rate)).clamp(-1.0, 1.0) * 32767.0) as i16;
        for _ in 0..channels {
            b.extend_from_slice(&v.to_le_bytes());
        }
    }
    std::fs::write(path, b).expect("write wav");
}

/// 1 kHz tone at amplitude `amp` during [from, to), silence elsewhere.
fn burst(from: f64, to: f64, amp: f64) -> impl Fn(f64) -> f64 {
    move |t| {
        if (from..to).contains(&t) {
            amp * (2.0 * std::f64::consts::PI * 1000.0 * t).sin()
        } else {
            0.0
        }
    }
}

/// Decode the output's audio to mono f32 at 48 kHz.
fn decode_audio(path: &Path) -> Vec<f32> {
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-map", "0:a:0", "-f", "f32le", "-ac", "1", "-ar", "48000", "-",
        ])
        .output()
        .expect("ffmpeg");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o.stdout
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

/// First and last sample index with |x| > threshold.
fn active_range(x: &[f32], threshold: f32) -> (usize, usize) {
    let first = x
        .iter()
        .position(|v| v.abs() > threshold)
        .expect("no signal");
    let last = x
        .iter()
        .rposition(|v| v.abs() > threshold)
        .expect("no signal");
    (first, last)
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| f64::from(*v) * f64::from(*v)).sum::<f64>() / x.len() as f64).sqrt()
}

fn audio_comp(dir: &Path, fps: u32, duration: f64, audio: serde_json::Value) -> PathBuf {
    let c = serde_json::json!({
        "version": 1, "width": 64, "height": 64, "fps": fps, "duration": duration,
        "background": "#000000",
        "assets": {
            "burst": {"type": "audio", "src": "burst.wav"},
            "long": {"type": "audio", "src": "long.wav"}
        },
        "audio": audio,
        "layers": [{"id": "r", "type": "rect", "width": 10, "height": 10, "color": "#FFFFFF",
                    "animations": [{"property": "x", "keyframes": [{"time": 0, "value": 0}, {"time": duration, "value": 50}]}]}]
    });
    let p = dir.join("audio.json");
    std::fs::write(&p, c.to_string()).expect("write comp");
    p
}

#[test]
fn audio_offset_trim_and_length_are_exact() {
    let dir = tempdir("audio-align");
    // 44.1 kHz stereo source (exercises resampling): burst at 0.5..0.6 s.
    write_wav(&dir.join("burst.wav"), 44_100, 2, 2.0, burst(0.5, 0.6, 0.5));
    // Mono source longer than the composition (must be trimmed, not extend the file).
    write_wav(
        &dir.join("long.wav"),
        48_000,
        1,
        10.0,
        burst(0.0, 10.0, 0.05),
    );
    for fps in [30u32, 60] {
        // start 1.0 + (0.5 - trimStart 0.25) => burst at 1.25..1.35 s.
        let comp = audio_comp(
            &dir,
            fps,
            3.0,
            serde_json::json!([{"asset": "burst", "start": 1.0, "trimStart": 0.25}]),
        );
        let out = dir.join(format!("a{fps}.mp4"));
        let o = run(args![
            "render",
            comp.as_os_str(),
            "-o",
            out.as_os_str(),
            "--force"
        ]);
        assert_eq!(code(&o), 0, "{}", stderr(&o));
        let x = decode_audio(&out);
        // Exact length: 3 s at 48 kHz (the AAC priming/padding is removed by the edit list).
        assert_eq!(x.len(), 144_000, "fps {fps}");
        let (on, off) = active_range(&x, 0.1);
        let frame = 48_000 / fps as usize;
        assert!(on.abs_diff(60_000) < frame / 8, "onset {on} (fps {fps})");
        assert!(off.abs_diff(64_800) < frame / 8, "offset {off} (fps {fps})");
    }

    // A source longer than the composition is cut at N/fps; the video is unchanged.
    let comp = audio_comp(&dir, 30, 2.0, serde_json::json!([{"asset": "long"}]));
    let out = dir.join("long.mp4");
    let o = run(args![
        "render",
        comp.as_os_str(),
        "-o",
        out.as_os_str(),
        "--force"
    ]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert_eq!(decode_audio(&out).len(), 96_000);
    let v = ffprobe_json(&out);
    assert_eq!(v["streams"][0]["nb_read_packets"], "60");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn audio_duration_gain_and_mixing() {
    let dir = tempdir("audio-mix");
    write_wav(&dir.join("burst.wav"), 48_000, 1, 2.0, burst(0.0, 2.0, 0.4));
    write_wav(&dir.join("long.wav"), 48_000, 1, 1.0, burst(0.0, 1.0, 0.4));
    // Track 0: 0.0..0.5 s at 0 dB (duration-limited). Track 1: 1.0..2.0 s at -6 dB.
    let comp = audio_comp(
        &dir,
        30,
        3.0,
        serde_json::json!([
            {"asset": "burst", "duration": 0.5},
            {"asset": "long", "start": 1.0, "gainDb": -6.0206}
        ]),
    );
    let out = dir.join("mix.mp4");
    let stats = dir.join("mix.stats.json");
    let o = run(args![
        "render",
        comp.as_os_str(),
        "-o",
        out.as_os_str(),
        "--stats-json",
        stats.as_os_str()
    ]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    let x = decode_audio(&out);
    assert_eq!(x.len(), 144_000);
    let a = rms(&x[2_400..21_600]); // 0.05..0.45 s
    let gap = rms(&x[26_400..45_600]); // 0.55..0.95 s: silent
    let b = rms(&x[50_400..93_600]); // 1.05..1.95 s
    let tail = rms(&x[100_800..]); // 2.1 s..end: silent (padded)
    assert!((a - 0.4 / 2f64.sqrt()).abs() < 0.01, "track 0 rms {a}");
    assert!(
        (b / a - 0.5).abs() < 0.01,
        "-6.02 dB must halve amplitude: {}",
        b / a
    );
    assert!(gap < 1e-3 && tail < 1e-3, "silence: {gap} {tail}");
    let s: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&stats).expect("stats")).expect("json");
    assert_eq!(s["audio"]["tracks"], 2);
    assert_eq!(s["audio"]["sample_rate"], 48_000);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Linear fades: 0.5 s in, 0.5 s out ending where the clip stops playing
/// (here the 1.5 s source ends before the 3 s composition).
#[test]
fn audio_fades_follow_the_played_clip() {
    let dir = tempdir("audio-fade");
    write_wav(&dir.join("burst.wav"), 48_000, 1, 1.5, burst(0.0, 1.5, 0.4));
    write_wav(&dir.join("long.wav"), 48_000, 1, 1.0, burst(0.0, 1.0, 0.4));
    let comp = audio_comp(
        &dir,
        30,
        3.0,
        serde_json::json!([{"asset": "burst", "start": 0.5, "fadeIn": 0.5, "fadeOut": 0.5}]),
    );
    let out = dir.join("fade.mp4");
    let o = run(args!["render", comp.as_os_str(), "-o", out.as_os_str()]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    let x = decode_audio(&out);
    let full = 0.4 / 2f64.sqrt();
    // RMS over 50 ms windows centred on composition times.
    let at = |t: f64| {
        let c = (t * 48_000.0) as usize;
        rms(&x[c - 1_200..c + 1_200]) / full
    };
    assert!(at(0.55) < 0.12, "fade-in start {}", at(0.55));
    assert!((at(0.75) - 0.5).abs() < 0.06, "fade-in middle {}", at(0.75));
    assert!((at(1.25) - 1.0).abs() < 0.03, "plateau {}", at(1.25));
    assert!(
        (at(1.75) - 0.5).abs() < 0.06,
        "fade-out middle {}",
        at(1.75)
    );
    assert!(at(1.95) < 0.12, "fade-out end {}", at(1.95));
    assert!(rms(&x[96_000 + 2_400..]) < 1e-3, "silence after the clip");

    // Fades longer than what plays: an asset error (exit 3), not a crash.
    let comp = audio_comp(
        &dir,
        30,
        3.0,
        serde_json::json!([{"asset": "long", "fadeIn": 0.6, "fadeOut": 0.6}]),
    );
    let o = run(args![
        "render",
        comp.as_os_str(),
        "-o",
        dir.join("x.mp4").as_os_str()
    ]);
    assert_eq!(code(&o), 3, "{}", stderr(&o));
    assert!(stderr(&o).contains("fadeIn + fadeOut"), "{}", stderr(&o));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn audio_errors_are_reported_without_artifacts() {
    let dir = tempdir("audio-errors");
    write_wav(&dir.join("burst.wav"), 48_000, 1, 1.0, burst(0.0, 1.0, 0.4));
    std::fs::write(dir.join("long.wav"), b"not audio at all").expect("write");
    let out = dir.join("x.mp4");
    // Not decodable as audio: asset error (3).
    let comp = audio_comp(&dir, 30, 1.0, serde_json::json!([{"asset": "long"}]));
    let o = run(args!["render", comp.as_os_str(), "-o", out.as_os_str()]);
    assert_eq!(code(&o), 3, "{}", stderr(&o));
    assert!(stderr(&o).contains("$.assets.long"), "{}", stderr(&o));
    // Trim past the end of the source: asset error (3), never silently empty.
    let comp = audio_comp(
        &dir,
        30,
        1.0,
        serde_json::json!([{"asset": "burst", "trimStart": 1.5}]),
    );
    let o = run(args!["render", comp.as_os_str(), "-o", out.as_os_str()]);
    assert_eq!(code(&o), 3, "{}", stderr(&o));
    assert!(
        stderr(&o).contains("$.audio[0].trimStart"),
        "{}",
        stderr(&o)
    );
    // Placement errors are validation errors (2).
    let comp = audio_comp(
        &dir,
        30,
        1.0,
        serde_json::json!([{"asset": "burst", "start": 1.0}]),
    );
    let o = run(args!["validate", comp.as_os_str()]);
    assert_eq!(code(&o), 2, "{}", stderr(&o));
    assert_dir_contents(&dir, &["audio.json", "burst.wav", "long.wav"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------- video layers (P2.4)

/// RGBA pixels of a PNG, decoded by FFmpeg.
fn png_rgba(path: &Path) -> Vec<u8> {
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .output()
        .expect("ffmpeg");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    o.stdout
}

/// H.264 (yuv420p, B-frames, short GOP) made from the AVI fixture: frame i
/// has green ≈ 40 + 16 i and a white block at source x = 2 i.
fn h264_clip(dir: &Path) -> PathBuf {
    let avi = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/schema/fixtures/valid/assets/clip.avi");
    let mp4 = dir.join("clip.mp4");
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-i"])
        .arg(&avi)
        .args(["-c:v", "libx264", "-pix_fmt", "yuv420p", "-crf", "4"])
        .args(["-g", "4", "-bf", "2"])
        .arg(&mp4)
        .output()
        .expect("ffmpeg");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    mp4
}

#[test]
fn video_layer_from_h264_maps_frames_and_is_worker_independent() {
    let dir = tempdir("video");
    h264_clip(&dir);
    let comp = dir.join("comp.json");
    let doc = serde_json::json!({"version": 1, "width": 320, "height": 240, "fps": 30, "duration": 1,
        "background": "#000000",
        "assets": {"clip": {"type": "video", "src": "clip.mp4"}},
        "layers": [{"id": "v", "type": "video", "asset": "clip", "width": 320, "height": 240, "fit": "stretch"}]});
    std::fs::write(&comp, doc.to_string()).expect("write");
    let o = run(args!["validate", &comp]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert!(String::from_utf8_lossy(&o.stdout).contains("1 videos"));

    // Frame 15 = 0.5 s → source frame floor(0.5 × 12) = 6: block at source
    // x 12..18 → output x 120..180, rows 90..150; green ≈ 40 + 96.
    let png = dir.join("f15.png");
    let o = run(args!["frame", &comp, "--frame", "15", "-o", &png]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    let px = png_rgba(&png);
    let at = |x: usize, y: usize| &px[(y * 320 + x) * 4..(y * 320 + x) * 4 + 4];
    assert!(
        at(150, 120).iter().take(3).all(|&c| c > 225),
        "block: {:?}",
        at(150, 120)
    );
    assert!(
        at(100, 120)[0] < 200,
        "left of the block: {:?}",
        at(100, 120)
    );
    let g = i32::from(at(50, 205)[1]);
    assert!((g - 136).abs() <= 8, "green {g} for source frame 6");

    let mut mp4s = Vec::new();
    for w in ["1", "3"] {
        let out = dir.join(format!("w{w}.mp4"));
        let o = run(args!["render", &comp, "-o", &out, "--workers", w]);
        assert_eq!(code(&o), 0, "{}", stderr(&o));
        mp4s.push(std::fs::read(&out).expect("mp4"));
    }
    assert!(mp4s[0] == mp4s[1], "workers=3 MP4 differs from workers=1");
}

#[test]
fn broken_video_asset_is_an_asset_error() {
    let dir = tempdir("video-broken");
    std::fs::write(dir.join("fake.mp4"), b"not a video").expect("write");
    let comp = dir.join("comp.json");
    let doc = serde_json::json!({"version": 1, "width": 32, "height": 32, "fps": 30, "duration": 1,
        "background": "#000000",
        "assets": {"clip": {"type": "video", "src": "fake.mp4"}},
        "layers": [{"id": "v", "type": "video", "asset": "clip", "width": 32, "height": 32}]});
    std::fs::write(&comp, doc.to_string()).expect("write");
    let o = run(args!["validate", &comp]);
    assert_eq!(code(&o), 3, "{}", stderr(&o));
    assert!(stderr(&o).contains("$.assets.clip"), "{}", stderr(&o));
}

/// PNG width and height from the IHDR chunk.
fn png_size(path: &Path) -> (u32, u32) {
    let b = std::fs::read(path).expect("png");
    let be = |i: usize| u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
    (be(16), be(20))
}

#[test]
fn sheet_lays_out_cells_and_validates_times() {
    let dir = tempdir("sheet");
    let comp = dir.join("c.json");
    std::fs::write(
        &comp,
        serde_json::json!({"version": 1, "width": 160, "height": 90, "fps": 10, "duration": 2,
            "background": "#FF0000", "layers": []})
        .to_string(),
    )
    .expect("write");
    let out = dir.join("s.png");
    // 3 cells, 2 per row: 2 rows of 40x23 (90/160*40 = 22.5 -> 23), 8 px gaps.
    let o = run(args![
        "sheet",
        comp.as_os_str(),
        "--at",
        "0,1,2",
        "--cols",
        "2",
        "--width",
        "40",
        "-o",
        out.as_os_str()
    ]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert_eq!(png_size(&out), (2 * 40 + 3 * 8, 2 * 23 + 3 * 8));
    // t = 2 is the composition end: clamped to the last frame (1.9 s).
    assert!(
        stderr(&o).contains("0.000s 1.000s 1.900s"),
        "{}",
        stderr(&o)
    );
    // Default: 10 evenly spaced cells, 5 per row.
    let o = run(args![
        "sheet",
        comp.as_os_str(),
        "--width",
        "32",
        "-o",
        out.as_os_str(),
        "--force"
    ]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert!(stderr(&o).contains("10 cells"), "{}", stderr(&o));
    let o = run(args![
        "sheet",
        comp.as_os_str(),
        "--every",
        "0",
        "-o",
        out.as_os_str(),
        "--force"
    ]);
    assert_eq!(code(&o), 2, "{}", stderr(&o));
    let o = run(args![
        "sheet",
        comp.as_os_str(),
        "--at",
        "3",
        "-o",
        out.as_os_str(),
        "--force"
    ]);
    assert_eq!(code(&o), 2, "{}", stderr(&o));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn measure_reports_layer_adhoc_and_batch_metrics() {
    let dir = tempdir("measure");
    let font = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../packages/schema/fixtures/valid/assets/Inter-Regular.ttf");
    std::fs::copy(&font, dir.join("Inter.ttf")).expect("copy font");
    let comp = dir.join("c.json");
    std::fs::write(
        &comp,
        serde_json::json!({"version": 1, "width": 160, "height": 90, "fps": 10, "duration": 1, "background": "#000000",
            "assets": {"inter": {"type": "font", "src": "Inter.ttf", "family": "Inter"}},
            "layers": [{"id": "title", "type": "text", "text": "Hello world", "fontFamily": "Inter",
                        "fontSize": 20, "color": "#FFFFFF", "maxWidth": 70}]})
        .to_string(),
    )
    .expect("write");
    let json = |o: &std::process::Output| -> Vec<serde_json::Value> {
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| serde_json::from_str(l).expect("json line"))
            .collect()
    };
    // Existing layer: wrapped onto two lines by maxWidth.
    let o = run(args!["measure", comp.as_os_str(), "--layer", "title"]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    let m = &json(&o)[0];
    assert_eq!(m["width"], 70.0);
    let lines: Vec<&str> = m["lines"]
        .as_array()
        .expect("lines")
        .iter()
        .map(|l| l["text"].as_str().expect("text"))
        .collect();
    assert_eq!(lines, ["Hello", "world"]);
    // The space at the soft break has no glyph, so no cluster.
    assert_eq!(m["clusters"].as_array().map(Vec::len), Some(10));

    // Ad-hoc text matches the same text measured as a layer.
    let o = run(args![
        "measure",
        comp.as_os_str(),
        "--text",
        "Hello",
        "--font",
        "Inter",
        "--size",
        "20"
    ]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert_eq!(json(&o)[0]["lines"][0]["width"], m["lines"][0]["width"]);

    // Batch: one result per line; letterSpacing widens by 5 x 2 px.
    let batch = dir.join("b.jsonl");
    std::fs::write(
        &batch,
        "{\"text\":\"Hello\",\"fontFamily\":\"Inter\",\"fontSize\":20}\n\n\
         {\"runs\":[{\"text\":\"Hello\",\"letterSpacing\":2}],\"fontFamily\":\"Inter\",\"fontSize\":20}\n",
    )
    .expect("write");
    let o = run(args![
        "measure",
        comp.as_os_str(),
        "--batch",
        batch.as_os_str()
    ]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    let r = json(&o);
    assert_eq!(r.len(), 2);
    let w = |v: &serde_json::Value| v["lines"][0]["width"].as_f64().expect("width");
    assert!((w(&r[1]) - w(&r[0]) - 10.0).abs() < 0.01, "{r:?}");

    // Errors name the request and exit as invalid.
    std::fs::write(
        &batch,
        "{\"text\":\"x\",\"fontFamily\":\"Nope\",\"fontSize\":20}\n",
    )
    .expect("write");
    let o = run(args![
        "measure",
        comp.as_os_str(),
        "--batch",
        batch.as_os_str()
    ]);
    assert_eq!(code(&o), 2);
    assert!(
        stderr(&o).contains("request 1: fontFamily"),
        "{}",
        stderr(&o)
    );
    let o = run(args!["measure", comp.as_os_str(), "--layer", "nope"]);
    assert_eq!(code(&o), 2);
}

#[test]
fn transparent_background_frame_is_rgba_and_render_is_rejected() {
    let dir = tempdir("transparent");
    let comp = dir.join("c.json");
    std::fs::write(
        &comp,
        serde_json::json!({"version": 1, "width": 64, "height": 48, "fps": 10, "duration": 1,
            "background": "transparent",
            "layers": [{"id": "r", "type": "rect", "width": 10, "height": 10, "color": "#FFFFFF"}]})
        .to_string(),
    )
    .expect("write");
    let png = dir.join("f.png");
    let o = run(args![
        "frame",
        comp.as_os_str(),
        "--frame",
        "0",
        "-o",
        png.as_os_str()
    ]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    let bytes = std::fs::read(&png).expect("png");
    assert_eq!(bytes[25], 6, "PNG color type 6 = RGBA");
    let o = run(args![
        "render",
        comp.as_os_str(),
        "-o",
        dir.join("o.mp4").as_os_str()
    ]);
    assert_eq!(code(&o), 2);
    assert!(stderr(&o).contains("H.264 MP4 has none"), "{}", stderr(&o));
    assert!(!dir.join("o.mp4").exists());
}

/// Minimal HTTP/1.1 GET against the preview server: (status, body).
fn http_get(port: u16, target: &str, host: &str) -> (u16, Vec<u8>) {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
    write!(
        s,
        "GET {target} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .expect("send");
    let mut buf = Vec::new();
    s.read_to_end(&mut buf).expect("read");
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n").expect("head") + 4;
    let head = String::from_utf8_lossy(&buf[..split]).into_owned();
    let status = head
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .expect("status");
    (status, buf[split..].to_vec())
}

/// Start `fluxframe preview` on a free port; returns the child and port.
fn spawn_preview(comp: &Path) -> (std::process::Child, u16) {
    use std::io::{BufRead, BufReader};
    let mut child = Command::new(bin())
        .args([
            OsStr::new("preview"),
            comp.as_os_str(),
            OsStr::new("--port"),
            OsStr::new("0"),
        ])
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn preview");
    let mut lines = BufReader::new(child.stderr.take().expect("stderr")).lines();
    let url = lines
        .by_ref()
        .map_while(Result::ok)
        .find(|l| l.starts_with("preview: "))
        .expect("url line");
    let port: u16 = url
        .split("127.0.0.1:")
        .nth(1)
        .and_then(|r| r.split('/').next())
        .and_then(|p| p.parse().ok())
        .expect("port");
    // Keep draining stderr so the server never blocks on a full pipe.
    std::thread::spawn(move || for _ in lines.map_while(Result::ok) {});
    (child, port)
}

#[test]
fn preview_reloads_when_an_asset_changes() {
    let dir = tempdir("preview-asset");
    let svg = dir.join("box.svg");
    let write_svg = |fill: &str| {
        std::fs::write(
            &svg,
            format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><rect width="16" height="16" fill="{fill}"/></svg>"#),
        )
        .expect("write svg");
    };
    write_svg("#ff0000");
    let comp = dir.join("c.json");
    std::fs::write(
        &comp,
        serde_json::json!({"version": 1, "width": 32, "height": 24, "fps": 10, "duration": 1,
            "background": "#000000",
            "assets": {"box": {"type": "svg", "src": "box.svg"}},
            "layers": [{"id": "b", "type": "svg", "asset": "box", "width": 16, "height": 16}]})
        .to_string(),
    )
    .expect("write comp");
    let (mut child, port) = spawn_preview(&comp);
    let host = format!("127.0.0.1:{port}");
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let info: serde_json::Value =
            serde_json::from_slice(&http_get(port, "/info", &host).1).expect("json");
        let v1 = info["version"].as_u64().expect("version");
        let red = http_get(port, "/frame?i=0", &host).1;
        std::thread::sleep(std::time::Duration::from_millis(20));
        // Only the asset changes (the size changes too, so the stamp differs
        // even on coarse mtime file systems).
        write_svg("#00ff00\" opacity=\"1");
        let info: serde_json::Value =
            serde_json::from_slice(&http_get(port, "/info", &host).1).expect("json");
        assert!(info["version"].as_u64() > Some(v1), "{info}");
        assert!(info["error"].is_null(), "{info}");
        assert_ne!(http_get(port, "/frame?i=0", &host).1, red);
        // Unchanged files: no further reload.
        let v2 = info["version"].as_u64();
        let again: serde_json::Value =
            serde_json::from_slice(&http_get(port, "/info", &host).1).expect("json");
        assert_eq!(again["version"].as_u64(), v2);
    }));
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

/// ffprobe one entry of the first stream of `kind` ("v" or "a").
fn probe_entry(path: &Path, kind: &str, entry: &str) -> String {
    let o = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            &format!("{kind}:0"),
            "-show_entries",
            entry,
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// Integrated loudness (LUFS) and true peak (dBTP) of a file's audio.
fn loudness_of(path: &Path) -> (f64, f64) {
    let o = Command::new("ffmpeg")
        .args(["-hide_banner", "-nostats", "-i"])
        .arg(path)
        .args([
            "-map",
            "0:a:0",
            "-af",
            "loudnorm=print_format=json",
            "-f",
            "null",
            "-",
        ])
        .output()
        .expect("ffmpeg");
    let err = String::from_utf8_lossy(&o.stderr);
    let get = |k: &str| -> f64 {
        let at = err.rfind(&format!("\"{k}\"")).expect("loudnorm key");
        err[at..]
            .split('"')
            .nth(3)
            .and_then(|v| v.parse().ok())
            .expect("number")
    };
    (get("input_i"), get("input_tp"))
}

#[test]
fn alpha_video_codecs_keep_transparency() {
    let dir = tempdir("alpha-video");
    write_wav(&dir.join("burst.wav"), 48_000, 1, 2.0, burst(0.0, 2.0, 0.2));
    let comp = dir.join("c.json");
    std::fs::write(
        &comp,
        serde_json::json!({"version": 1, "width": 64, "height": 48, "fps": 30, "duration": 1,
            "background": "transparent",
            "assets": {"burst": {"type": "audio", "src": "burst.wav"}},
            "audio": [{"asset": "burst"}],
            "layers": [{"id": "r", "type": "rect", "x": 8, "y": 8, "width": 20, "height": 20,
                        "color": "#FF0000", "opacity": 0.5}]})
        .to_string(),
    )
    .expect("write comp");
    for (ext, vcodec, acodec) in [("mov", "prores", "pcm_s24le"), ("webm", "vp9", "opus")] {
        let out = dir.join(format!("o.{ext}"));
        let stats = dir.join(format!("o.{ext}.json"));
        let o = run(args![
            "render",
            comp.as_os_str(),
            "-o",
            out.as_os_str(),
            "--stats-json",
            stats.as_os_str()
        ]);
        assert_eq!(code(&o), 0, "{ext}: {}", stderr(&o));
        assert_eq!(probe_entry(&out, "v", "stream=codec_name"), vcodec);
        assert_eq!(probe_entry(&out, "a", "stream=codec_name"), acodec);
        // Decode one frame (libvpx keeps VP9 alpha) and check alpha values.
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error"]);
        if ext == "webm" {
            cmd.args(["-c:v", "libvpx-vp9"]);
        }
        let d = cmd
            .arg("-i")
            .arg(&out)
            .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .output()
            .expect("decode");
        assert_eq!(d.stdout.len(), 64 * 48 * 4, "{ext}");
        let alpha = |x: usize, y: usize| d.stdout[(y * 64 + x) * 4 + 3];
        assert!(
            alpha(40, 40) < 4,
            "{ext}: background alpha {}",
            alpha(40, 40)
        );
        let a = i32::from(alpha(18, 18));
        assert!((a - 128).abs() <= 6, "{ext}: half-opaque rect alpha {a}");
        let s: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&stats).expect("stats")).expect("json");
        assert_eq!(s["probe"]["codec"], vcodec);
    }
    // H.264 has no alpha; a mismatched --codec is rejected; neither leaves files.
    let mp4 = dir.join("o.mp4");
    let o = run(args!["render", comp.as_os_str(), "-o", mp4.as_os_str()]);
    assert_eq!(code(&o), 2, "{}", stderr(&o));
    assert!(
        stderr(&o).contains(".mov (ProRes 4444) or .webm (VP9)"),
        "{}",
        stderr(&o)
    );
    let o = run(args![
        "render",
        comp.as_os_str(),
        "-o",
        dir.join("x.mov").as_os_str(),
        "--codec",
        "vp9"
    ]);
    assert_eq!(code(&o), 2, "{}", stderr(&o));
    assert!(stderr(&o).contains("writes .webm files"), "{}", stderr(&o));
    let o = run(args![
        "render",
        comp.as_os_str(),
        "-o",
        dir.join("x.mov").as_os_str(),
        "--codec",
        "av1"
    ]);
    assert_eq!(code(&o), 2, "{}", stderr(&o));
    assert!(!mp4.exists() && !dir.join("x.mov").exists());

    // An opaque scene in WebM has no alpha plane.
    let opaque = dir.join("opaque.json");
    std::fs::write(
        &opaque,
        std::fs::read_to_string(&comp)
            .expect("read")
            .replace("\"transparent\"", "\"#102030\""),
    )
    .expect("write");
    let out = dir.join("opaque.webm");
    let o = run(args!["render", opaque.as_os_str(), "-o", out.as_os_str()]);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert!(stderr(&o).contains("vp9 yuv420p,"), "{}", stderr(&o));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn loudness_normalizes_the_mix() {
    let dir = tempdir("loudness");
    write_wav(
        &dir.join("burst.wav"),
        48_000,
        1,
        3.0,
        burst(0.0, 3.0, 0.05),
    );
    write_wav(&dir.join("long.wav"), 48_000, 1, 3.0, burst(0.0, 3.0, 0.9));
    let render = |name: &str, track: &str, loudness: serde_json::Value| {
        let mut c: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(audio_comp(
                &dir,
                30,
                3.0,
                serde_json::json!([{"asset": track}]),
            ))
            .expect("read"),
        )
        .expect("json");
        c["loudness"] = loudness;
        let comp = dir.join(format!("{name}.json"));
        std::fs::write(&comp, c.to_string()).expect("write");
        // The "loud" case checks the peak on lossless PCM (.mov): lossy AAC
        // was seen to overshoot a gated sine's true peak by about 0.9 dB.
        let ext = if name == "loud" { "mov" } else { "mp4" };
        let out = dir.join(format!("{name}.{ext}"));
        let stats = dir.join(format!("{name}.stats.json"));
        let o = run(args![
            "render",
            comp.as_os_str(),
            "-o",
            out.as_os_str(),
            "--stats-json",
            stats.as_os_str()
        ]);
        assert_eq!(code(&o), 0, "{}", stderr(&o));
        let s: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&stats).expect("stats")).expect("json");
        (out, s, stderr(&o))
    };
    // Quiet tone raised to -20 LUFS.
    let (out, s, _) = render("quiet", "burst", serde_json::json!({"target": -20}));
    let (i, _) = loudness_of(&out);
    assert!((i + 20.0).abs() < 0.5, "integrated {i}");
    let l = &s["audio"]["loudness"];
    assert_eq!(l["target_lufs"], -20.0);
    assert!(
        l["gain_db"].as_f64().is_some_and(|g| (g - 9.0).abs() < 0.5),
        "{l}"
    );

    // A sine's loudness is close to its peak, so the -9 dBTP ceiling wins
    // over the -5 LUFS target.
    let (out, s, err) = render(
        "loud",
        "long",
        serde_json::json!({"target": -5, "truePeak": -9}),
    );
    let (i, tp) = loudness_of(&out);
    assert!(tp <= -9.0 + 0.05, "true peak {tp}");
    assert!(i < -8.0, "integrated {i}");
    assert!(err.contains("ceiling limits the gain"), "{err}");
    assert!(s["audio"]["loudness"]["gain_db"].as_f64().is_some(), "{s}");

    // Loudness without audio is a validation error.
    let comp = dir.join("silent.json");
    std::fs::write(
        &comp,
        serde_json::json!({"version": 1, "width": 64, "height": 64, "fps": 30, "duration": 1,
            "background": "#000000", "loudness": {"target": -14}, "layers": []})
        .to_string(),
    )
    .expect("write");
    let o = run(args![
        "render",
        comp.as_os_str(),
        "-o",
        dir.join("s.mp4").as_os_str()
    ]);
    assert_eq!(code(&o), 2, "{}", stderr(&o));
    assert!(stderr(&o).contains("$.loudness"), "{}", stderr(&o));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn preview_serves_frames_and_reloads_on_change() {
    let dir = tempdir("preview");
    let comp = dir.join("c.json");
    let write = |bg: &str| {
        std::fs::write(
            &comp,
            serde_json::json!({"version": 1, "width": 32, "height": 24, "fps": 10, "duration": 1,
                "background": bg, "layers": []})
            .to_string(),
        )
        .expect("write");
    };
    write("#FF0000");
    let (mut child, port) = spawn_preview(&comp);
    let host = format!("127.0.0.1:{port}");
    let get = |t: &str| http_get(port, t, &host);
    let json = |t: &str| -> serde_json::Value { serde_json::from_slice(&get(t).1).expect("json") };

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let (code, page) = get("/");
        assert_eq!(code, 200);
        assert!(String::from_utf8_lossy(&page).contains("FluxFrame preview"));
        let info = json("/info");
        assert_eq!(
            (info["frames"].as_u64(), info["width"].as_u64()),
            (Some(10), Some(32))
        );
        let (code, red) = get("/frame?i=3");
        assert_eq!(code, 200);
        assert_eq!(&red[1..4], b"PNG");
        assert_eq!(get("/frame?i=10").0, 404);
        assert_eq!(get("/nope").0, 404);
        assert_eq!(
            http_get(port, "/", "evil.example:80").0,
            403,
            "foreign Host rejected"
        );

        // Edit: a new version and a different frame.
        let v1 = info["version"].as_u64().expect("version");
        std::thread::sleep(std::time::Duration::from_millis(20));
        write("#0000FF");
        let info = json("/info");
        assert!(info["version"].as_u64() > Some(v1), "{info}");
        assert_ne!(get("/frame?i=3").1, red);

        // Broken JSON: the error is reported, the last good frame stays.
        std::fs::write(&comp, "{ not json").expect("write");
        let info = json("/info");
        assert!(
            info["error"].as_str().is_some_and(|e| !e.is_empty()),
            "{info}"
        );
        assert_eq!(get("/frame?i=3").0, 200);
    }));
    let _ = child.kill();
    let _ = child.wait();
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}
