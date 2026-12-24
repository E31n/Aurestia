use crate::stretch::TsStream;
use crate::util::{Result, fail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig, SupportedStreamConfig};
use opus_pure::{OggOpusReader, OpusDecoder, Trim};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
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
    write: AtomicUsize,
    read: AtomicUsize,
}

impl SpscRing {
    fn new(capacity_samples: usize) -> Self {
        let cap = capacity_samples.next_power_of_two().max(1024);
        let mut data = Vec::with_capacity(cap);
        for _ in 0..cap {
            data.push(AtomicU32::new(0));
        }
        Self {
            data,
            mask: cap - 1,
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    fn capacity(&self) -> usize {
        self.data.len()
    }

    fn available(&self) -> usize {
        let w = self.write.load(Ordering::Acquire);
        let r = self.read.load(Ordering::Acquire);
        w.saturating_sub(r)
    }

    fn push(&self, samples: &[f32], stop: &AtomicBool) -> bool {
        let cap = self.capacity();
        loop {
            if stop.load(Ordering::Relaxed) {
                return false;
            }
            let w = self.write.load(Ordering::Relaxed);
            let r = self.read.load(Ordering::Acquire);
            if cap - w.saturating_sub(r) >= samples.len() {
                for (i, &sample) in samples.iter().enumerate() {
                    self.data[(w + i) & self.mask].store(sample.to_bits(), Ordering::Relaxed);
                }
                self.write.store(w + samples.len(), Ordering::Release);
                return true;
            }
            thread::sleep(Duration::from_millis(2));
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
    pub ring_capacity_samples: usize,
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

struct LoopSource {
    path: PathBuf,
    reader: OggOpusReader<BufReader<File>>,
    decoder: OpusDecoder,
    trim: Trim,
    channels: usize,
    scratch: Vec<f32>,
}

impl LoopSource {
    fn open(path: &Path) -> Result<Self> {
        let file = BufReader::new(File::open(path)?);
        let reader = OggOpusReader::new_strict(file)?;
        let channels = reader.head().channel_count as usize;
        if channels == 0 || channels > 2 {
            return fail("soak source must be mono or stereo");
        }
        let decoder = reader.head().decoder(48_000)?;
        let trim = Trim::new(reader.head(), 48_000, channels)?;
        Ok(Self {
            path: path.to_path_buf(),
            reader,
            decoder,
            trim,
            channels,
            scratch: vec![0.0f32; opus_pure::MAX_PACKET_SAMPLES * channels],
        })
    }

    fn reopen(&mut self) -> Result<()> {
        *self = Self::open(&self.path)?;
        Ok(())
    }

    fn append_next_packet(&mut self, pending: &mut Vec<f32>) -> Result<bool> {
        let mut packet = opus_pure::OggPacket::default();
        if !self.reader.read_packet_into(&mut packet)? {
            return Ok(false);
        }
        let n = self
            .decoder
            .decode(&packet.data, opus_pure::MAX_PACKET_SAMPLES, &mut self.scratch)?;
        pending.extend_from_slice(self.trim.keep(&packet, &self.scratch[..n * self.channels]));
        Ok(true)
    }
}

fn producer_thread(
    source_path: PathBuf,
    ring: Arc<SpscRing>,
    stop: Arc<AtomicBool>,
    counters: Arc<SoakCounters>,
    error: Arc<Mutex<Option<String>>>,
    channels: usize,
    output_rate: u32,
) {
    let outcome = (|| -> Result<()> {
        let mut source = LoopSource::open(&source_path)?;
        let mut stretch = TsStream::new_rates(48_000, output_rate, channels, 0.75, 0.0)?;
        let mut pending: Vec<f32> = Vec::new();
        let mut in_frame = 0usize;
        let mut out_block = vec![0.0f32; 1024 * channels];
        while !stop.load(Ordering::Relaxed) {
            // Keep a little decoded input buffered ahead of the stretcher.
            let mut guard = 0;
            while (pending.len() / channels).saturating_sub(in_frame) < 2048 && guard < 64 {
                if !source.append_next_packet(&mut pending)? {
                    source.reopen()?;
                }
                guard += 1;
            }
            let avail_frames = (pending.len() / channels).saturating_sub(in_frame);
            if avail_frames == 0 {
                continue;
            }
            let take_frames = avail_frames.min(2048);
            let start = in_frame * channels;
            let end = (in_frame + take_frames) * channels;
            let moved = stretch.process(&pending[start..end], &mut out_block)?;
            in_frame += moved.used;
            if moved.made > 0 {
                let produced = &out_block[..moved.made * channels];
                if !ring.push(produced, &stop) {
                    break;
                }
                counters.producer_blocks.fetch_add(1, Ordering::Relaxed);
                counters
                    .producer_samples
                    .fetch_add(produced.len() as u64, Ordering::Relaxed);
            }
            if in_frame > 4096 {
                let drop_samples = in_frame * channels;
                pending.drain(0..drop_samples);
                in_frame = 0;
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

fn run_playback(device: &cpal::Device, config: StreamConfig, source_path: &Path, seconds: u64) -> Result<SoakStats> {
    let channels = config.channels as usize;
    let sample_rate = config.sample_rate;
    let ring = Arc::new(SpscRing::new(sample_rate as usize * channels * 2));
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

    let source_path = source_path.to_path_buf();
    let producer_ring = Arc::clone(&ring);
    let producer_stop = Arc::clone(&stop);
    let producer_counters = Arc::clone(&counters);
    let producer_err = Arc::clone(&producer_error);
    let producer = thread::Builder::new()
        .name("spk04-producer".to_string())
        .spawn(move || {
            producer_thread(
                source_path,
                producer_ring,
                producer_stop,
                producer_counters,
                producer_err,
                channels,
                sample_rate,
            )
        })?;

    // Fill the ring before starting the device so startup is not an underrun.
    let prefill = (sample_rate as usize * channels).min(ring.capacity() / 2);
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
        thread::sleep(Duration::from_millis(10));
    }

    stream.play()?;
    let negotiated_buffer = stream.buffer_size().unwrap_or(0);
    let started = Instant::now();
    let mut last_report = Duration::from_secs(0);
    loop {
        let elapsed = started.elapsed();
        if elapsed >= Duration::from_secs(seconds) {
            break;
        }
        if elapsed.saturating_sub(last_report) >= Duration::from_secs(60) {
            last_report = elapsed;
            eprintln!(
                "soak progress: {:.0}s / {seconds}s, underrun events {}, callbacks {}",
                elapsed.as_secs_f64(),
                counters.underrun_events.load(Ordering::Relaxed),
                counters.callbacks.load(Ordering::Relaxed)
            );
        }
        if let Ok(guard) = producer_error.lock()
            && guard.is_some()
        {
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

    Ok(SoakStats {
        device: format!("{device}"),
        config: format!("F32 {} ch, {} Hz", channels, sample_rate),
        buffer_size_frames: negotiated_buffer,
        ring_capacity_samples: ring.capacity(),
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
    })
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
        normal_status = format!("{status}");
        if !status.success() {
            return fail(format!("normal-priority CPU load failed: {status}"));
        }
    }

    let mut load_child = spawn_burn_child(soak_seconds, true)?;
    let source = fixtures_dir.join("opus_60s.opus");
    let mut stats = run_playback(&device, config, &source, soak_seconds)?;
    let load_status = load_child.wait()?;
    let below_status = format!("{load_status}");
    if !load_status.success() {
        return fail(format!("below-normal CPU load failed: {load_status}"));
    }
    stats.load_normal_status = normal_status;
    stats.load_below_normal_status = below_status;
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
