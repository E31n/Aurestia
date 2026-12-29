//! In-memory WAVEFORMATEXTENSIBLE and AAC-LC with isolated speaker signals.

use super::{Codec, Decoded, ErrorCode, decode_all, hint, open_bytes};

fn wave(mask: u32, frames: &[[i16; 6]]) -> Vec<u8> {
    let size = (frames.len() * 12) as u32;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((60 + size).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(40_u32.to_le_bytes());
    bytes.extend([0xfe, 0xff, 6, 0]);
    bytes.extend(48_000_u32.to_le_bytes());
    bytes.extend((48_000_u32 * 12).to_le_bytes());
    bytes.extend([12, 0, 16, 0, 22, 0, 16, 0]);
    bytes.extend(mask.to_le_bytes());
    bytes.extend([1, 0, 0, 0, 0, 0, 16, 0, 128, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71]);
    bytes.extend(b"data");
    bytes.extend(size.to_le_bytes());
    bytes.extend(frames.iter().flatten().flat_map(|sample| sample.to_le_bytes()));
    bytes
}

#[test]
fn wave_surround_reaches_stereo_with_the_same_timeline() {
    let frames = [
        [0, 0, 16384, 0, 0, 0],
        [0, 0, 0, 16384, 0, 0],
        [0, 0, 0, 0, 16384, 0],
        [0, 0, 0, 0, 0, 16384],
        [i16::MIN; 6],
    ];
    for mask in [0x3f, 0x60f] {
        let mut decoder = open_bytes(wave(mask, &frames), hint(Codec::Wav)).expect("valid 5.1");
        assert_eq!(decoder.source_format().channels, Some(6));
        assert_eq!(decoder.format().channels, Some(2));
        assert_eq!(decoder.frames(), Some(5));
        let samples = decode_all(&mut decoder);
        let center = samples[0];
        assert!((center - 0.1464466).abs() < 1e-6);
        assert_eq!(&samples[..8], &[center, center, 0.0, 0.0, center, 0.0, 0.0, center]);
        assert_eq!(&samples[8..], &[-1.0, -1.0]);
        decoder.seek_frame(2).expect("seek by input frame");
        assert_eq!(decode_all(&mut decoder), samples[4..]);
    }
}

#[test]
fn wave_requires_a_real_mask_even_when_the_demuxer_fills_in_the_blanks() {
    for mask in [0, 0x1f] {
        let result = open_bytes(wave(mask, &[[0; 6]; 4]), hint(Codec::Wav));
        assert!(matches!(result, Err(error) if error.code == ErrorCode::Unsupported));
    }
}

// Write one AAC-LC raw_data_block. One channel uses perceptual noise substitution
// in its lowest band, all others have no bands. No external encoder or media.
fn aac_block(elements: &[u8], active: usize) -> Vec<u8> {
    let mut bits = Vec::new();
    let mut put = |value: u16, width: u32| {
        bits.extend((0..width).rev().map(|shift| ((value >> shift) & 1) as u8));
    };
    let mut tags = [0_u16; 4];
    let mut channel = 0;
    for &element in elements {
        put(u16::from(element), 3);
        put(tags[element as usize], 4);
        tags[element as usize] += 1;
        if element == 1 {
            put(0, 1); // independent windows in a pair
        }
        for _ in 0..if element == 1 { 2 } else { 1 } {
            put(170, 8); // global gain
            put(0, 4); // long window
            put(u16::from(channel == active), 6);
            put(0, 1); // no prediction
            if channel == active {
                put(13, 4); // NOISE_HCB
                put(1, 5); // one band
                put(256, 9); // zero noise offset
            }
            put(0, 3); // no pulse, TNS or gain control
            channel += 1;
        }
    }
    put(7, 3); // end
    bits.resize(bits.len().next_multiple_of(8), 0);
    bits.as_chunks::<8>()
        .0
        .iter()
        .map(|byte| byte.iter().fold(0, |value, bit| (value << 1) | bit))
        .collect()
}

fn adts(config: u8, elements: &[u8], active: usize) -> Vec<u8> {
    let block = aac_block(elements, active);
    let size = block.len() + 7;
    let mut frame = vec![
        0xff,
        0xf1,
        0x4c | (config >> 2), // MPEG-4 AAC-LC at 48 kHz
        (config << 6) | (size >> 11) as u8,
        (size >> 3) as u8,
        ((size as u8) << 5) | 0x1f,
        0xfc,
    ];
    frame.extend(block);
    frame.repeat(3)
}

#[test]
fn aac_center_first_and_lfe_last_are_routed_before_downmix() {
    for (config, elements, active, left, right) in [
        (3, &[0, 1][..], 0, true, true),
        (4, &[0, 1, 0], 3, true, true),
        (5, &[0, 1, 1], 3, true, false),
        (6, &[0, 1, 1, 3], 0, true, true),
        (6, &[0, 1, 1, 3], 1, true, false),
        (6, &[0, 1, 1, 3], 2, false, true),
        (6, &[0, 1, 1, 3], 3, true, false),
        (6, &[0, 1, 1, 3], 4, false, true),
        (6, &[0, 1, 1, 3], 5, false, false),
    ] {
        let mut decoder = open_bytes(adts(config, elements, active), hint(Codec::Aac)).expect("AAC-LC");
        assert_eq!(decoder.source_format().channels, Some(config));
        assert_eq!(decoder.format().channels, Some(2));
        let pcm = decode_all(&mut decoder);
        assert_eq!(pcm.len(), 3 * 1024 * 2);
        assert!(pcm.iter().all(|sample| sample.is_finite()));
        let audible = |side: usize| pcm.as_chunks::<2>().0.iter().any(|frame| frame[side] != 0.0);
        assert_eq!((audible(0), audible(1)), (left, right), "{config}, input {active}");
        if left && right {
            assert!(pcm.as_chunks::<2>().0.iter().all(|frame| frame[0] == frame[1]));
        }
    }
}

#[test]
fn aac_mp4_configuration_overrides_a_stereo_container_hint() {
    use symphonia::core::audio::layouts;
    use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoderOptions, well_known::CODEC_ID_AAC};
    use symphonia::core::packet::Packet;
    use symphonia::core::units::{Duration, Timestamp};

    let mut params = AudioCodecParameters::new();
    params
        .for_codec(CODEC_ID_AAC)
        .with_channels(layouts::CHANNEL_LAYOUT_STEREO)
        .with_extra_data(Box::new([0x11, 0xb0])); // AAC-LC, 48 kHz, configuration 6
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .expect("5.1 AudioSpecificConfig");
    for (active, plane) in [(0, 2), (1, 0), (2, 1), (3, 4), (4, 5), (5, 3)] {
        decoder.reset();
        let block = aac_block(&[0, 1, 1, 3], active);
        let packet = Packet::new(0, Timestamp::new(0), Duration::new(1024), block);
        let buffer = decoder.decode(&packet).expect("valid raw AAC frame");
        assert_eq!(buffer.spec().channels(), &layouts::CHANNEL_LAYOUT_AAC_5P1);
        let mut pcm = vec![0.0_f32; buffer.samples_interleaved()];
        buffer.copy_to_slice_interleaved(&mut pcm);
        for channel in 0..6 {
            let audible = pcm.as_chunks::<6>().0.iter().any(|frame| frame[channel] != 0.0);
            assert_eq!(audible, channel == plane, "element {active} to plane {channel}");
        }
    }
}

#[test]
fn aac_rejects_ambiguous_or_incomplete_elements_instead_of_reusing_planes() {
    for elements in [&[0, 1, 1][..], &[0, 1, 1, 0], &[1, 1, 1]] {
        let mut decoder = open_bytes(adts(6, elements, 0), hint(Codec::Aac)).expect("5.1 header");
        let mut pcm = Vec::new();
        assert_eq!(
            decoder.next(&mut pcm).expect_err("wrong elements").code,
            ErrorCode::Unsupported
        );
        assert!(pcm.is_empty());
    }
    let unsupported = open_bytes(adts(7, &[0, 1, 1, 1, 3], 0), hint(Codec::Aac));
    assert!(matches!(unsupported, Err(error) if error.code == ErrorCode::Unsupported));
    let mut changed = adts(3, &[0, 1], 0);
    changed.extend(adts(5, &[0, 1, 1], 0));
    let mut decoder = open_bytes(changed, hint(Codec::Aac)).expect("initial 3.0 header");
    let mut pcm = Vec::new();
    for _ in 0..3 {
        assert_eq!(decoder.next(&mut pcm).expect("3.0 frame"), Decoded::Frames(1024));
    }
    assert_eq!(
        decoder.next(&mut pcm).expect_err("changed header").code,
        ErrorCode::Unsupported
    );
}
