use crate::opus_cmp::decode_opus_ogg_kind;
use crate::stretch::TsStream;
use crate::symphonia_decode::OpusKind;
use crate::util::{Result, fail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig, SupportedStreamConfig};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub struct OutputProbe {
    pub host: String,
    pub device: String,
    pub device_id: String,
    pub default_config: String,
    pub supported_configs: Vec<String>,
    pub output_device_count: usize,
}

pub fn probe_output() -> Result<OutputProbe> {
    let host = cpal::default_host();
    let host_name = host.id().name().to_string();
    let output_device_count = host.output_devices().map(|devices| devices.count()).unwrap_or(0);
    let device = host.default_output_device().ok_or_else(|| {
        Box::new(std::io::Error::other("no default output device")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    let device_name = format!("{device}");
    let device_id = match device.id() {
        Ok(id) => format!("{id:?}"),
        Err(e) => format!("<error: {e}>"),
    };
    let default_config = match device.default_output_config() {
        Ok(cfg) => format_supported(&cfg),
        Err(e) => format!("<error: {e}>"),
    };
    let mut supported_configs = Vec::new();
    if let Ok(configs) = device.supported_output_configs() {
        for range in configs.take(16) {
            supported_configs.push(format!(
                "{} {} ch, {}..{} Hz, buffer {:?}",
                range.sample_format(),
                range.channels(),
                range.min_sample_rate(),
                range.max_sample_rate(),
                range.buffer_size()
            ));
        }
    }
    Ok(OutputProbe {
        host: host_name,
        device: device_name,
        device_id,
        default_config,
        supported_configs,
        output_device_count,
    })
}

fn format_supported(cfg: &SupportedStreamConfig) -> String {
    format!(
        "{} {} ch, {} Hz, buffer {:?}",
        cfg.sample_format(),
        cfg.channels(),
        cfg.sample_rate(),
        cfg.buffer_size()
    )
}

fn choose_f32_config(device: &cpal::Device) -> Result<SupportedStreamConfig> {
    let default = device.default_output_config()?;
    if default.sample_format() == SampleFormat::F32 && default.channels() <= 2 {
        return Ok(default);
    }
    let mut best: Option<(u8, SupportedStreamConfig)> = None;
    let configs = device.supported_output_configs()?;
    for range in configs {
        if range.sample_format() != SampleFormat::F32 || range.channels() > 2 || range.channels() == 0 {
            continue;
        }
        let Some(cfg) = range.try_with_standard_sample_rate() else {
            continue;
        };
        let score = (if cfg.channels() == 2 { 4 } else { 0 }) + (if cfg.sample_rate() == 48_000 { 2 } else { 0 }) + 1;
        let replace = best.as_ref().map(|(s, _)| score > *s).unwrap_or(true);
        if replace {
            best = Some((score, cfg));
        }
    }
    match best {
        Some((_, cfg)) => Ok(cfg),
        None => fail("no F32 mono/stereo output configuration found"),
    }
}

struct SpscRing {
    data: Vec<AtomicU32>,
    mask: usize,
    capacity: usize,
    write: AtomicUsize,
    read: AtomicUsize,
}

impl SpscRing {
    fn new(capacity_samples: usize) -> Self {
        let capacity = capacity_samples.max(1);
        let storage = capacity.next_power_of_two().max(1024);
        let mut data = Vec::with_capacity(storage);
        for _ in 0..storage {
            data.push(AtomicU32::new(0));
        }
        Self {
            data,
            mask: storage - 1,
            capacity,
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    fn capacity(&self) -> usize {
        self.capacity
    }

    fn available(&self) -> usize {
        let w = self.write.load(Ordering::Acquire);
        let r = self.read.load(Ordering::Acquire);
        w.saturating_sub(r)
    }

    fn free_samples(&self) -> usize {
        self.capacity.saturating_sub(self.available())
    }

    fn consumed_samples(&self) -> usize {
        self.read.load(Ordering::Acquire)
    }

    fn push(&self, samples: &[f32], stop: &AtomicBool) -> bool {
        loop {
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            let w = self.write.load(Ordering::Relaxed);
            let r = self.read.load(Ordering::Acquire);
            if self.capacity.saturating_sub(w.saturating_sub(r)) >= samples.len() {
                for (i, &sample) in samples.iter().enumerate() {
                    self.data[(w + i) & self.mask].store(sample.to_bits(), Ordering::Relaxed);
                }
                self.write.store(w + samples.len(), Ordering::Release);
                return true;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Consume the chain's output and multiply by zero right before the device.
    /// Returns how many samples came from the ring; the caller counts underruns.
    fn drain_to_silence(&self, out: &mut [f32]) -> usize {
        let r = self.read.load(Ordering::Relaxed);
        let w = self.write.load(Ordering::Acquire);
        let avail = w.saturating_sub(r);
        let take = avail.min(out.len());
        for i in 0..take {
            let bits = self.data[(r + i) & self.mask].load(Ordering::Relaxed);
            let sample = f32::from_bits(bits);
            let silent = sample * 0.0;
            out[i] = if silent.is_finite() { silent } else { 0.0 };
        }
        for sample in out[take..].iter_mut() {
            *sample = 0.0;
        }
        if take > 0 {
            self.read.store(r + take, Ordering::Release);
        }
        take
    }
}

#[derive(Default)]
struct SoakCounters {
    callbacks: AtomicU64,
    frames_requested: AtomicU64,
    frames_filled: AtomicU64,
    underrun_events: AtomicU64,
    underrun_frames: AtomicU64,
    producer_blocks: AtomicU64,
    producer_samples: AtomicU64,
}

pub struct SoakStats {
    pub device: String,
    pub config: String,
    pub buffer_size_frames: u32,
    pub sample_rate: u32,
    pub ring_capacity_samples: usize,
    pub ring_capacity_frames: usize,
    pub elapsed_seconds: f64,
    pub callbacks: u64,
    pub frames_requested: u64,
    pub frames_filled: u64,
    pub underrun_events: u64,
    pub underrun_frames: u64,
    pub cpal_errors: Vec<String>,
    pub producer_blocks: u64,
    pub producer_samples: u64,
    pub producer_error: Option<String>,
    pub load_normal_status: String,
    pub load_below_normal_status: String,
}

fn producer_thread(
    source: Vec<f32>,
    ring: Arc<SpscRing>,
    stop: Arc<AtomicBool>,
    counters: Arc<SoakCounters>,
    error: Arc<Mutex<Option<String>>>,
    channels: usize,
    output_rate: u32,
) {
    let outcome = (|| -> Result<()> {
        if channels == 0 || !source.len().is_multiple_of(channels) {
            return fail("soak source is not frame aligned");
        }
        let source_frames = source.len() / channels;
        if source_frames == 0 {
            return fail("soak source is empty");
        }
        let mut stream =
            TsStream::new_with_source_frames(output_rate, channels, 0.75, 0.0, Some(source_frames as u64))?;
        stream.set_loop(Some((0, source_frames as u64)))?;
        stream.set_max_supply_frames(2048);
        let mut out_block = vec![0.0f32; 1024 * channels];
        let mut acked_frames = 0u64;
        while !stop.load(Ordering::Relaxed) {
            let consumed_frames = (ring.consumed_samples() / channels) as u64;
            if consumed_frames > acked_frames {
                stream.acknowledge_frames(consumed_frames)?;
                acked_frames = consumed_frames;
            }
            let free_frames = ring.free_samples() / channels;
            if free_frames == 0 {
                thread::sleep(Duration::from_millis(1));
                continue;
            }
            let cap = free_frames.min(1024);
            let moved = stream.process(&source, &mut out_block[..cap * channels])?;
            if moved.made > 0 {
                if !ring.push(&out_block[..moved.made * channels], &stop) {
                    break;
                }
                counters.producer_blocks.fetch_add(1, Ordering::Relaxed);
                counters
                    .producer_samples
                    .fetch_add((moved.made * channels) as u64, Ordering::Relaxed);
            }
            if moved.used == 0 && moved.made == 0 {
                thread::sleep(Duration::from_millis(1));
            }
        }
        Ok(())
    })();
    if let Err(err) = outcome {
        if let Ok(mut slot) = error.lock() {
            *slot = Some(err.to_string());
        }
        stop.store(true, Ordering::Relaxed);
    }
}

pub fn validate_soak_stats(stats: &SoakStats) -> Result<()> {
    if stats.elapsed_seconds <= 0.0 {
        return fail("soak elapsed time is not positive");
    }
    if stats.callbacks == 0 {
        return fail("soak had zero device callbacks");
    }
    if stats.frames_requested == 0 || stats.frames_filled == 0 {
        return fail("soak had zero audio frames");
    }
    if stats.frames_filled != stats.frames_requested {
        return fail(format!(
            "soak filled {} of {} requested frames",
            stats.frames_filled, stats.frames_requested
        ));
    }
    if stats.underrun_events != 0 || stats.underrun_frames != 0 {
        return fail(format!(
            "soak had {} underrun events and {} underrun frames",
            stats.underrun_events, stats.underrun_frames
        ));
    }
    if !stats.cpal_errors.is_empty() {
        return fail(format!("soak cpal errors: {:?}", stats.cpal_errors));
    }
    if let Some(err) = &stats.producer_error {
        return fail(format!("soak producer failed: {err}"));
    }
    if stats.producer_blocks == 0 || stats.producer_samples == 0 {
        return fail("soak producer made no progress");
    }
    let expected_frames = (stats.elapsed_seconds * f64::from(stats.sample_rate)).round().max(0.0) as u64;
    if expected_frames == 0 {
        return fail("soak expected frame count is zero");
    }
    let tolerance = ((expected_frames as f64) * 0.01).max(f64::from(stats.sample_rate));
    let diff = stats.frames_requested.abs_diff(expected_frames) as f64;
    if diff > tolerance {
        return fail(format!(
            "soak requested frames {} do not fit {:.3} s at {} Hz (expected about {}, difference {:.3} s)",
            stats.frames_requested,
            stats.elapsed_seconds,
            stats.sample_rate,
            expected_frames,
            diff / f64::from(stats.sample_rate)
        ));
    }
    if stats.buffer_size_frames > 0 {
        let expected_callbacks = stats.frames_requested.div_ceil(u64::from(stats.buffer_size_frames));
        let callback_slack = (expected_callbacks / 50).max(3);
        if stats.callbacks.abs_diff(expected_callbacks) > callback_slack {
            return fail(format!(
                "soak callbacks {} do not fit frames {} / buffer {} (expected about {})",
                stats.callbacks, stats.frames_requested, stats.buffer_size_frames, expected_callbacks
            ));
        }
    }
    Ok(())
}

fn run_playback(device: &cpal::Device, config: StreamConfig, source_path: &Path, seconds: u64) -> Result<SoakStats> {
    if seconds == 0 {
        return fail("soak duration must be positive");
    }
    let channels = config.channels as usize;
    let sample_rate = config.sample_rate;
    if channels == 0 {
        return fail("soak output has zero channels");
    }
    let source = decode_opus_ogg_kind(source_path, OpusKind::Pure)?;
    if source.len() < channels * 48_000 {
        return fail("soak source decoded to less than one second");
    }
    if !source.len().is_multiple_of(channels) {
        return fail("soak source does not match output channel layout");
    }
    let ring = Arc::new(SpscRing::new(sample_rate as usize * channels / 5));
    let stop = Arc::new(AtomicBool::new(false));
    let counters = Arc::new(SoakCounters::default());
    let producer_error = Arc::new(Mutex::new(None));
    let cpal_errors: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    let data_ring = Arc::clone(&ring);
    let data_counters = Arc::clone(&counters);
    let err_slot = Arc::clone(&cpal_errors);
    let data_channels = channels;
    let stream = device.build_output_stream(
        config,
        move |data: &mut [f32], _info: &cpal::OutputCallbackInfo| {
            let filled = data_ring.drain_to_silence(data);
            let frames = (data.len() / data_channels) as u64;
            let filled_frames = (filled / data_channels) as u64;
            data_counters.callbacks.fetch_add(1, Ordering::Relaxed);
            data_counters.frames_requested.fetch_add(frames, Ordering::Relaxed);
            data_counters.frames_filled.fetch_add(filled_frames, Ordering::Relaxed);
            if filled_frames < frames {
                data_counters.underrun_events.fetch_add(1, Ordering::Relaxed);
                data_counters
                    .underrun_frames
                    .fetch_add(frames - filled_frames, Ordering::Relaxed);
            }
        },
        move |err| {
            if let Ok(mut list) = err_slot.lock() {
                list.push(format!("{:?}: {}", err.kind(), err));
            }
        },
        None,
    )?;

    let producer_ring = Arc::clone(&ring);
    let producer_stop = Arc::clone(&stop);
    let producer_counters = Arc::clone(&counters);
    let producer_err = Arc::clone(&producer_error);
    let producer = thread::Builder::new()
        .name("spk04-producer".to_string())
        .spawn(move || {
            producer_thread(
                source,
                producer_ring,
                producer_stop,
                producer_counters,
                producer_err,
                channels,
                sample_rate,
            )
        })?;

    // Wait for the producer to fill most of the 200 ms ring before starting the device.
    let prefill = ring.capacity() * 3 / 4;
    let prefill_deadline = Instant::now() + Duration::from_secs(20);
    while ring.available() < prefill {
        if let Ok(guard) = producer_error.lock()
            && guard.is_some()
        {
            break;
        }
        if Instant::now() >= prefill_deadline {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }

    stream.play()?;
    let negotiated_buffer = stream.buffer_size().unwrap_or(0);
    let started = Instant::now();
    let mut last_report = Duration::from_secs(0);
    let mut last_progress_frames = counters.frames_requested.load(Ordering::Relaxed);
    let mut last_progress_at = Instant::now();
    let mut stall_error: Option<String> = None;
    loop {
        let elapsed = started.elapsed();
        if elapsed >= Duration::from_secs(seconds) {
            break;
        }
        if elapsed.saturating_sub(last_report) >= Duration::from_secs(60) {
            last_report = elapsed;
            eprintln!(
                "soak progress: {:.0}s / {seconds}s, underrun events {}, callbacks {}, frames requested {}",
                elapsed.as_secs_f64(),
                counters.underrun_events.load(Ordering::Relaxed),
                counters.callbacks.load(Ordering::Relaxed),
                counters.frames_requested.load(Ordering::Relaxed)
            );
        }
        if let Ok(guard) = producer_error.lock()
            && guard.is_some()
        {
            break;
        }
        let frames = counters.frames_requested.load(Ordering::Relaxed);
        if frames > last_progress_frames {
            last_progress_frames = frames;
            last_progress_at = Instant::now();
        } else if last_progress_at.elapsed() >= Duration::from_secs(2) {
            stall_error = Some(format!(
                "soak playback stalled: no callback frames for {:.1} s (callbacks {}, frames {})",
                last_progress_at.elapsed().as_secs_f64(),
                counters.callbacks.load(Ordering::Relaxed),
                frames
            ));
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let elapsed = started.elapsed();
    stop.store(true, Ordering::Relaxed);
    let _ = stream.pause();
    drop(stream);
    let _ = producer.join();

    let producer_error_value = producer_error.lock().ok().and_then(|g| g.clone());
    let cpal_error_list = cpal_errors.lock().map(|g| g.clone()).unwrap_or_default();
    let stats = SoakStats {
        device: format!("{device}"),
        config: format!("F32 {} ch, {} Hz", channels, sample_rate),
        buffer_size_frames: negotiated_buffer,
        sample_rate,
        ring_capacity_samples: ring.capacity(),
        ring_capacity_frames: ring.capacity() / channels,
        elapsed_seconds: elapsed.as_secs_f64(),
        callbacks: counters.callbacks.load(Ordering::Relaxed),
        frames_requested: counters.frames_requested.load(Ordering::Relaxed),
        frames_filled: counters.frames_filled.load(Ordering::Relaxed),
        underrun_events: counters.underrun_events.load(Ordering::Relaxed),
        underrun_frames: counters.underrun_frames.load(Ordering::Relaxed),
        cpal_errors: cpal_error_list,
        producer_blocks: counters.producer_blocks.load(Ordering::Relaxed),
        producer_samples: counters.producer_samples.load(Ordering::Relaxed),
        producer_error: producer_error_value,
        load_normal_status: String::new(),
        load_below_normal_status: String::new(),
    };
    if let Some(err) = stall_error {
        return fail(err);
    }
    validate_soak_stats(&stats)?;
    Ok(stats)
}

fn spawn_burn_child(seconds: u64, below_normal: bool) -> Result<Child> {
    let exe = std::env::current_exe()?;
    if !below_normal {
        let child = Command::new(&exe)
            .args(["--burn", &seconds.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()?;
        return Ok(child);
    }
    let exe_ps = exe.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$psi = New-Object System.Diagnostics.ProcessStartInfo; \
         $psi.FileName = '{exe_ps}'; \
         $psi.Arguments = '--burn {seconds}'; \
         $psi.UseShellExecute = $false; \
         $psi.CreateNoWindow = $true; \
         $p = [System.Diagnostics.Process]::Start($psi); \
         if ($p -eq $null) {{ exit 3 }} \
         $p.PriorityClass = [System.Diagnostics.ProcessPriorityClass]::BelowNormal; \
         $p.WaitForExit(); \
         exit $p.ExitCode"
    );
    let child = Command::new("powershell")
        .args(["-NoProfile", "-Command", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()?;
    Ok(child)
}

fn terminate_child(child: &mut Child) {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

pub fn run_soak_under_load(fixtures_dir: &Path, normal_load_seconds: u64, soak_seconds: u64) -> Result<SoakStats> {
    if soak_seconds == 0 {
        return fail("soak duration must be positive");
    }
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or_else(|| {
        Box::new(std::io::Error::other("no default output device")) as Box<dyn std::error::Error + Send + Sync>
    })?;
    let chosen = choose_f32_config(&device)?;
    let config = chosen.config();

    let mut normal_status = String::from("skipped");
    if normal_load_seconds > 0 {
        let mut child = spawn_burn_child(normal_load_seconds, false)?;
        let status = child.wait()?;
        normal_status = format!("preplay-{normal_load_seconds}s: {status}");
        if !status.success() {
            return fail(format!("normal-priority CPU load failed: {status}"));
        }
    }

    let mut load_child = spawn_burn_child(soak_seconds, true)?;
    let source = fixtures_dir.join("opus_60s.opus");
    let playback = run_playback(&device, config, &source, soak_seconds);
    let mut stats = match playback {
        Ok(stats) => stats,
        Err(err) => {
            terminate_child(&mut load_child);
            return Err(err);
        }
    };
    let load_status = load_child.wait()?;
    let below_status = format!("{load_status}");
    if !load_status.success() {
        return fail(format!("below-normal CPU load failed: {load_status}"));
    }
    stats.load_normal_status = normal_status;
    stats.load_below_normal_status = below_status;
    validate_soak_stats(&stats)?;
    Ok(stats)
}

pub fn burn_seconds(seconds: u64) -> Result<()> {
    let threads = thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut handles = Vec::with_capacity(threads);
    for id in 0..threads {
        handles.push(thread::spawn(move || {
            let mut x = 0x9e37_79b9_7f4a_7c15u64 ^ (id as u64 + 1);
            while Instant::now() < deadline {
                for _ in 0..1_000_000 {
                    x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                }
                std::hint::black_box(x);
            }
        }));
    }
    for handle in handles {
        if handle.join().is_err() {
            return fail("burn thread panicked");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_stats() -> SoakStats {
        let sample_rate = 48_000u32;
        let elapsed_seconds = 600.0;
        let buffer_size_frames = 480u32;
        let frames = (elapsed_seconds * f64::from(sample_rate)) as u64;
        SoakStats {
            device: "test".to_string(),
            config: "F32 2 ch, 48000 Hz".to_string(),
            buffer_size_frames,
            sample_rate,
            ring_capacity_samples: 19_200,
            ring_capacity_frames: 9_600,
            elapsed_seconds,
            callbacks: frames / u64::from(buffer_size_frames),
            frames_requested: frames,
            frames_filled: frames,
            underrun_events: 0,
            underrun_frames: 0,
            cpal_errors: Vec::new(),
            producer_blocks: 30_000,
            producer_samples: frames * 2,
            producer_error: None,
            load_normal_status: "preplay-120s: exit status: 0".to_string(),
            load_below_normal_status: "exit status: 0".to_string(),
        }
    }

    #[test]
    fn soak_ring_is_200ms_and_producer_streams_the_loop() {
        let sample_rate = 48_000u32;
        let channels = 2usize;
        let ring = Arc::new(SpscRing::new(sample_rate as usize * channels / 5));
        assert_eq!(ring.capacity(), 19_200);
        assert_eq!(ring.capacity() / channels, sample_rate as usize / 5);

        let frames = sample_rate as usize;
        let mut source = Vec::with_capacity(frames * channels);
        for i in 0..frames {
            let s = (std::f32::consts::TAU * 440.0 * i as f32 / sample_rate as f32).sin() * 0.5;
            source.push(s);
            source.push(s);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let counters = Arc::new(SoakCounters::default());
        let error = Arc::new(Mutex::new(None));
        let handle = thread::spawn({
            let ring = Arc::clone(&ring);
            let stop = Arc::clone(&stop);
            let counters = Arc::clone(&counters);
            let error = Arc::clone(&error);
            move || producer_thread(source, ring, stop, counters, error, channels, sample_rate)
        });

        let deadline = Instant::now() + Duration::from_secs(5);
        while ring.available() < ring.capacity() * 3 / 4 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        assert!(
            ring.available() >= ring.capacity() * 3 / 4,
            "producer did not fill the ring"
        );
        let mut sink = vec![0.0f32; 480 * channels];
        let took = ring.drain_to_silence(&mut sink);
        assert_eq!(took, 960);
        assert!(sink.iter().all(|&s| s == 0.0));
        thread::sleep(Duration::from_millis(5));
        stop.store(true, Ordering::Relaxed);
        handle.join().expect("producer thread must not panic");
        assert!(error.lock().unwrap().is_none());
        assert!(counters.producer_blocks.load(Ordering::Relaxed) > 0);
        assert!(counters.producer_samples.load(Ordering::Relaxed) > 0);
        assert!(ring.consumed_samples() >= 960);
    }

    #[test]
    fn soak_validation_rejects_zero_callbacks_and_frame_mismatch() {
        let valid = valid_stats();
        validate_soak_stats(&valid).expect("valid soak stats");

        let mut zero = valid_stats();
        zero.callbacks = 0;
        zero.frames_requested = 0;
        zero.frames_filled = 0;
        assert!(validate_soak_stats(&zero).is_err());

        let mut short = valid_stats();
        short.frames_requested /= 2;
        short.frames_filled = short.frames_requested;
        assert!(validate_soak_stats(&short).is_err());

        let mut underrun = valid_stats();
        underrun.underrun_events = 1;
        assert!(validate_soak_stats(&underrun).is_err());
    }
}
