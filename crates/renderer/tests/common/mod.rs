//! Shared test helpers: renderers for scenes with video layers decode with
//! the real FFmpeg pipeline (`ffmpeg`/`ffprobe` from PATH, as in CI).

#![allow(dead_code)]

use std::path::Path;

use fluxframe_core::{CompiledScene, Limits, VideoSource, VideoSourceFactory};
use fluxframe_encoder::video::{probe_video, SharedVideoDecoders};
use fluxframe_renderer::SkiaCpuRenderer;

/// Per-thread decoder factory for the scene's videos (`None` without videos).
pub fn video_factory(scene: &CompiledScene) -> Option<Box<VideoSourceFactory>> {
    if scene.videos.is_empty() {
        return None;
    }
    let assets: Vec<_> = scene
        .videos
        .iter()
        .map(|v| {
            let info = probe_video(Path::new("ffprobe"), &v.path).expect("probe video fixture");
            (v.id.clone(), v.path.clone(), info)
        })
        .collect();
    let shared = SharedVideoDecoders::new(Path::new("ffmpeg"), &assets, 16);
    Some(Box::new(move || {
        Ok(Box::new(shared.handle()) as Box<dyn VideoSource>)
    }))
}

/// A renderer that can draw every valid fixture, video layers included.
pub fn renderer(scene: CompiledScene, limits: &Limits) -> SkiaCpuRenderer {
    let source = video_factory(&scene).map(|f| f().expect("video source"));
    SkiaCpuRenderer::with_videos(scene, limits, source).expect("renderer")
}
