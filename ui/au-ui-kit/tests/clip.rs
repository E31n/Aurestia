//! Generated clips, driven by the same background executor as a real window.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::home::ArtProblem;
use au_ui_kit::clip::{Clip, decoded_bytes};
use gif::{DisposalMethod, Frame};
use gpui_kit::TestAppContext;
use image::ExtendedColorType;
use image::codecs::webp::WebPEncoder;
use png::{BlendOp, DisposeOp};

type Pixel = [u8; 4];
const R: Pixel = [255, 0, 0, 255];
const B: Pixel = [0, 0, 255, 255];
const G: Pixel = [0, 255, 0, 255];
const CLEAR: Pixel = [0; 4];
const PALETTE: &[u8] = &[0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];

fn gif_bytes(side: u16, count: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut bytes, side, side, PALETTE).expect("gif");
        // Exercise full frames and a small patch like a blinking eye. Reuse the
        // encoded bytes across loops, as the player would with cached art.
        for i in 0..count {
            let width = if i < 2 { side } else { 1 };
            let pixels = vec![1 + (i % 3) as u8; usize::from(width).pow(2)];
            let mut frame = Frame::from_indexed_pixels(width, width, pixels, None);
            frame.delay = 4;
            frame.dispose = DisposalMethod::Keep;
            encoder.write_frame(&frame).expect("frame");
        }
    }
    bytes
}

fn small_gif() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut bytes, 3, 1, PALETTE).expect("gif");
        for (x, pixels, delay, disposal) in [
            (0, vec![1, 1, 0], 0, DisposalMethod::Keep),
            (0, vec![0, 3], 2, DisposalMethod::Previous),
            (0, vec![2], 3, DisposalMethod::Background),
            (2, vec![3], 4, DisposalMethod::Any),
        ] {
            let mut frame = Frame::from_indexed_pixels(pixels.len() as u16, 1, pixels, Some(0));
            frame.left = x;
            frame.delay = delay;
            frame.dispose = disposal;
            encoder.write_frame(&frame).expect("frame");
        }
    }
    bytes
}

fn apng() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 3, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_animated(4, 0).expect("animated");
    let mut writer = encoder.write_header().expect("header");
    for (x, pixels, delay, disposal, blend) in [
        (0, vec![R, R, CLEAR], 0, DisposeOp::None, BlendOp::Source),
        (0, vec![CLEAR, B], 2, DisposeOp::Previous, BlendOp::Over),
        (0, vec![G], 3, DisposeOp::Background, BlendOp::Source),
        (2, vec![B], 4, DisposeOp::None, BlendOp::Over),
    ] {
        writer.set_frame_dimension(pixels.len() as u32, 1).expect("width");
        writer.set_frame_position(x, 0).expect("position");
        writer.set_frame_delay(delay, 100).expect("time");
        writer.set_dispose_op(disposal).expect("dispose");
        writer.set_blend_op(blend).expect("blend");
        writer.write_image_data(&pixels.concat()).expect("pixels");
    }
    writer.finish().expect("end");
    bytes
}

fn chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend(tag);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    if !data.len().is_multiple_of(2) {
        out.push(0);
    }
}

fn webp() -> Vec<u8> {
    let mut body = b"WEBP".to_vec();
    chunk(&mut body, b"VP8X", &[0x12, 0, 0, 0, 2, 0, 0, 0, 0, 0]);
    chunk(&mut body, b"ANIM", &[0; 6]);
    for (x, pixels, delay, flags) in [
        (0, vec![R, R, CLEAR], 0, 2),
        (0, vec![CLEAR, B], 20, 0),
        (0, vec![G], 30, 3),
        (1, vec![B], 40, 0),
    ] {
        let w = pixels.len() as u8;
        let mut frame = vec![x, 0, 0, 0, 0, 0, w - 1, 0, 0, 0, 0, 0, delay, 0, 0, flags];
        let mut still = Vec::new();
        WebPEncoder::new_lossless(&mut still)
            .encode(&pixels.concat(), w.into(), 1, ExtendedColorType::Rgba8)
            .expect("webp");
        frame.extend(&still[12..]);
        chunk(&mut body, b"ANMF", &frame);
    }
    let mut bytes = Vec::new();
    chunk(&mut bytes, b"RIFF", &body);
    bytes
}

#[gpui_kit::test]
fn frames_are_exact(cx: &mut TestAppContext) {
    for (bytes, middle) in [(small_gif(), R), (apng(), R), (webp(), B)] {
        let mut clip = Clip::from_bytes(bytes, (3, 1));
        cx.update(|cx| clip.start(cx));
        for (now, delay, pixels) in [
            (0, 100, [R, R, CLEAR]),
            (100, 20, [R, B, CLEAR]),
            (120, 30, [G, middle, CLEAR]),
            (150, 40, [CLEAR, middle, B]),
            (190, 100, [R, R, CLEAR]),
        ] {
            cx.run_until_parked();
            let image = clip.frame(now);
            assert!(clip.ready());
            assert_eq!(image.frame_count(), 1);
            assert_eq!(image.delay(0).numer_denom_ms(), (delay, 1));
            let bgra = pixels.map(|[r, g, b, a]| [b, g, r, a]).concat();
            assert_eq!(image.as_bytes(0), Some(bgra.as_slice()));
            assert!(Arc::ptr_eq(&image, &clip.frame(now + u64::from(delay) - 1)));
        }
        assert_eq!(clip.length_ms(), 190);
    }
}

#[gpui_kit::test]
fn memory_is_bounded(cx: &mut TestAppContext) {
    let mut hero = Clip::from_bytes(gif_bytes(1200, 300), (1200, 1200));
    cx.update(|cx| hero.start(cx));
    let mut last = None;
    for index in 0..300 {
        cx.run_until_parked();
        let image = hero.frame(index * 40);
        let pixels = image.as_bytes(0).expect("hero");
        assert_eq!(pixels.len(), 1200 * 1200 * 4);
        assert_eq!(&pixels[..4], &[B, G, R][index as usize % 3]);
        assert_eq!(&pixels[pixels.len() - 4..], if index == 0 { &B } else { &G });
        assert_ne!(last, Some(image.id));
        last = Some(image.id);
        assert!(cx.read(decoded_bytes) < 60_000_000);
    }
    let mut scene = Clip::from_bytes(gif_bytes(1200, 12), (1200, 1200));
    let mut large = Clip::from_bytes(gif_bytes(2048, 12), (2048, 2048));
    cx.update(|cx| {
        scene.start(cx);
        large.start(cx);
    });
    let mut previous = [None; 3];
    for index in 0..15 {
        cx.run_until_parked();
        for (i, (clip, side, start)) in [
            (&mut hero, 1200, 12000),
            (&mut scene, 1200, 0),
            (&mut large, 2048, 0),
        ].into_iter().enumerate() {
            let frame = clip.frame(start + index * 40);
            assert_eq!(frame.as_bytes(0).expect("pixels").len(), side * side * 4);
            assert_ne!(previous[i], Some(frame.id));
            previous[i] = Some(frame.id);
            assert!(cx.read(decoded_bytes) <= 64 * 1024 * 1024);
        }
    }
    drop((scene, large, hero));
    cx.run_until_parked();
    assert_eq!(cx.read(decoded_bytes), 0);
}

#[gpui_kit::test]
fn clips_wait_until_needed(cx: &mut TestAppContext) {
    let mut clips: Vec<_> = (0..24).map(|_| Clip::from_bytes(gif_bytes(40, 20), (40, 40))).collect();
    cx.run_until_parked();
    assert_eq!(cx.read(decoded_bytes), 0);
    cx.update(|cx| clips[5].start(cx));
    cx.run_until_parked();
    assert!(clips[5].ready());
    assert_eq!(clips.iter().filter(|c| c.ready()).count(), 1);
    assert!(cx.read(decoded_bytes) <= 9 * 40 * 40 * 4);
    for clip in &mut clips {
        cx.update(|cx| clip.start(cx));
    }
    cx.run_until_parked();
    assert!(clips.iter().all(Clip::ready));
    assert!(cx.read(decoded_bytes) >= 24 * 40 * 40 * 4);
}

#[gpui_kit::test]
fn many_clips_share_the_budget(cx: &mut TestAppContext) {
    // Eight prefetched frames per clip would take 192 MiB before the visible frames.
    let bytes = gif_bytes(512, 16);
    let mut clips: Vec<_> = (0..24).map(|_| Clip::from_bytes(bytes.clone(), (512, 512))).collect();
    cx.update(|cx| {
        for clip in &mut clips {
            clip.start(cx);
        }
    });
    let mut previous = [None; 24];
    for step in 0..5 {
        cx.run_until_parked();
        assert!(cx.read(decoded_bytes) <= 64 * 1024 * 1024);
        assert!(cx.read(decoded_bytes) >= 24 * 1024 * 1024);
        for (clip, last) in clips.iter_mut().zip(&mut previous) {
            assert!(clip.ready());
            let image = clip.frame(step * 40);
            assert_ne!(*last, Some(image.id));
            *last = Some(image.id);
        }
    }
}

#[gpui_kit::test]
fn one_shot_finishes_after_its_last_delay(cx: &mut TestAppContext) {
    let mut clip = Clip::from_bytes(small_gif(), (3, 1));
    clip.set_looping(false);
    cx.update(|cx| clip.start(cx));
    cx.run_until_parked();
    assert_eq!(clip.length_ms(), 190);
    let first = clip.frame(500);
    let last = clip.frame(689);
    assert_ne!(first.id, last.id);
    assert!(!clip.finished());
    assert_eq!(last.id, clip.frame(690).id);
    assert!(clip.finished());
}

#[gpui_kit::test]
fn stops_when_nobody_looks(cx: &mut TestAppContext) {
    let mut clip = Clip::from_bytes(gif_bytes(100, 100), (50, 50));
    clip.set_still(true);
    cx.update(|cx| clip.start(cx));
    cx.run_until_parked();
    assert!(Arc::ptr_eq(&clip.frame(0), &clip.frame(1000)));
    assert_eq!(cx.read(decoded_bytes), 50 * 50 * 4);
    clip.resize((25, 25));
    cx.run_until_parked();
    let frame = clip.frame(1100);
    assert_eq!(frame.as_bytes(0).expect("resized").len(), 25 * 25 * 4);
    clip.stop();
    cx.run_until_parked();
    assert_eq!(cx.read(decoded_bytes), 25 * 25 * 4);
    drop(frame);
    assert_eq!(cx.read(decoded_bytes), 0);
    clip.set_still(false);
    cx.update(|cx| clip.start(cx));
    clip.stop();
    cx.run_until_parked();
    assert_eq!(cx.read(decoded_bytes), 0);
}

#[gpui_kit::test]
fn broken_clip_keeps_the_loop(cx: &mut TestAppContext) {
    let mut clip = Clip::from_bytes(b"GIF89a".to_vec(), (1, 1));
    cx.update(|cx| clip.start(cx));
    cx.run_until_parked();
    assert_eq!(clip.problem(), Some(ArtProblem::NotAnImage));
    assert!(!clip.ready());
    assert_eq!(cx.read(decoded_bytes), 0);
}
