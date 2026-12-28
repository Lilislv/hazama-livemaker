use crate::preview::ffmpeg_command;
use hazama_livemaker::vm::AudioEvent;
use std::collections::HashMap;
use std::io::{self, Write};
use std::process::Stdio;
use std::ptr::{addr_of, null_mut, read_volatile};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::Media::Audio::{
    HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE, waveOutClose,
    waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite,
};

const SAMPLE_RATE: u32 = 44_100;
/// 20 ms per mixer block (882 stereo frames = 1764 i16 samples = 3528 bytes).
const MIX_FRAMES: usize = 882;
const MIX_BUFFERS: usize = 4;

#[derive(Default)]
pub struct Audio {
    tracks: HashMap<String, Track>,
    recipes: HashMap<String, (String, bool, i32)>,
    muted: bool,
    mixer: Option<Mixer>,
}

struct Track {
    playing: bool,
    decoded: Option<Receiver<io::Result<Vec<i16>>>>,
    start: Instant,
    looping: bool,
    volume: u32,
    fade: Option<Fade>,
    paused: bool,
    offset_ms: u32,
}

struct Fade {
    start: Instant,
    duration: u32,
    from: u32,
    to: u32,
    stop: bool,
}

struct Voice {
    /// Interleaved stereo 44.1 kHz 16-bit PCM samples (`len() % 2 == 0`).
    samples: Vec<i16>,
    /// Current stereo frame cursor (`0..=total_frames`).
    frame_pos: usize,
    looping: bool,
    paused: bool,
    /// Current smoothly-ramped gain (`0.0..=1000.0`).
    current_vol: f32,
    /// Target gain (`0..=1000`).
    target_vol: u32,
    finished: bool,
}

impl Voice {
    fn new(samples: Vec<i16>, looping: bool, volume: u32, offset_ms: u32, paused: bool) -> Self {
        let total_frames = samples.len() / 2;
        let frame =
            (u64::from(offset_ms) * u64::from(SAMPLE_RATE) / 1000).min(usize::MAX as u64) as usize;
        let frame_pos = if looping && total_frames > 0 {
            frame % total_frames
        } else {
            frame.min(total_frames)
        };
        let finished = total_frames == 0 || (!looping && frame_pos >= total_frames);
        Self {
            samples,
            frame_pos,
            looping,
            paused,
            current_vol: volume as f32,
            target_vol: volume,
            finished,
        }
    }

    fn position_ms(&self) -> u32 {
        ((self.frame_pos as u64) * 1000 / u64::from(SAMPLE_RATE)).min(u64::from(u32::MAX)) as u32
    }
}

#[derive(Default)]
struct MixerState {
    voices: HashMap<String, Voice>,
    muted: bool,
}

struct Mixer {
    state: Arc<Mutex<MixerState>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Mixer {
    fn start(muted: bool) -> io::Result<Self> {
        let state = Arc::new(Mutex::new(MixerState {
            voices: HashMap::new(),
            muted,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel::<io::Result<()>>();
        let thread_state = Arc::clone(&state);
        let thread_stop = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("hazama-audio-mixer".into())
            .spawn(move || mixer_thread(thread_state, thread_stop, ready_tx))?;
        ready_rx
            .recv()
            .map_err(|_| io::Error::other("audio mixer thread exited early"))??;
        Ok(Self {
            state,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Mixer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Mix `frames` stereo frames from all active voices in `state` into `out` (length `frames * 2`),
/// applying per-voice software volume scaling and saturation without touching OS mixer levels.
fn mix_block(state: &mut MixerState, out: &mut [i16]) {
    let frames = out.len() / 2;
    if state.muted || state.voices.is_empty() {
        out.fill(0);
        // Still advance cursors when muted so BGM/voice timing & WAITPLAY keep working!
        for voice in state.voices.values_mut() {
            if voice.paused || voice.finished {
                continue;
            }
            let total = voice.samples.len() / 2;
            if total == 0 {
                voice.finished = true;
                continue;
            }
            voice.current_vol = voice.target_vol as f32;
            if voice.looping {
                voice.frame_pos = (voice.frame_pos + frames) % total;
            } else {
                voice.frame_pos = (voice.frame_pos + frames).min(total);
                if voice.frame_pos >= total {
                    voice.finished = true;
                }
            }
        }
        return;
    }

    let mut accum = [0i32; MIX_FRAMES * 2];
    let accum = &mut accum[..frames * 2];
    let inv_frames = if frames > 0 { 1.0 / frames as f32 } else { 0.0 };

    for voice in state.voices.values_mut() {
        if voice.paused || voice.finished {
            continue;
        }
        let total = voice.samples.len() / 2;
        if total == 0 {
            voice.finished = true;
            continue;
        }
        let start_vol = voice.current_vol;
        let end_vol = voice.target_vol as f32;
        let step = (end_vol - start_vol) * inv_frames;
        let mut vol = start_vol;
        for f in 0..frames {
            if voice.frame_pos >= total {
                if voice.looping {
                    voice.frame_pos = 0;
                } else {
                    voice.finished = true;
                    break;
                }
            }
            let gain = (vol * (1.0 / 1000.0)).clamp(0.0, 1.0);
            let idx = voice.frame_pos * 2;
            accum[f * 2] += (f32::from(voice.samples[idx]) * gain).round() as i32;
            accum[f * 2 + 1] += (f32::from(voice.samples[idx + 1]) * gain).round() as i32;
            voice.frame_pos += 1;
            if voice.frame_pos >= total && voice.looping {
                voice.frame_pos = 0;
            }
            vol += step;
        }
        if !voice.looping && voice.frame_pos >= total {
            voice.finished = true;
        }
        voice.current_vol = end_vol;
    }

    for (dst, &sum) in out.iter_mut().zip(accum.iter()) {
        *dst = sum.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    }
}

struct MixerBuffer {
    header: *mut WAVEHDR,
    pcm: Vec<i16>,
    in_flight: bool,
}

fn mixer_thread(
    state: Arc<Mutex<MixerState>>,
    stop: Arc<AtomicBool>,
    ready: mpsc::Sender<io::Result<()>>,
) {
    let format = WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: 2,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * 4,
        nBlockAlign: 4,
        wBitsPerSample: 16,
        cbSize: 0,
    };
    let mut handle: HWAVEOUT = null_mut();
    let header_size = std::mem::size_of::<WAVEHDR>() as u32;
    let open_res = unsafe {
        check(
            "open",
            waveOutOpen(&mut handle, WAVE_MAPPER, &format, 0, 0, 0),
        )
    };
    if let Err(err) = open_res {
        let _ = ready.send(Err(err));
        return;
    }

    let mut buffers = Vec::with_capacity(MIX_BUFFERS);
    for _ in 0..MIX_BUFFERS {
        let mut pcm = vec![0i16; MIX_FRAMES * 2];
        let header = Box::into_raw(Box::new(WAVEHDR {
            lpData: pcm.as_mut_ptr().cast(),
            dwBufferLength: (pcm.len() * 2) as u32,
            ..WAVEHDR::default()
        }));
        let prep = unsafe { check("prepare", waveOutPrepareHeader(handle, header, header_size)) };
        if let Err(err) = prep {
            unsafe {
                drop(Box::from_raw(header));
                waveOutReset(handle);
                for buf in buffers {
                    let b: MixerBuffer = buf;
                    if waveOutUnprepareHeader(handle, b.header, header_size) == 0 {
                        drop(Box::from_raw(b.header));
                    } else {
                        std::mem::forget(b.pcm);
                    }
                }
                waveOutClose(handle);
            }
            let _ = ready.send(Err(err));
            return;
        }
        buffers.push(MixerBuffer {
            header,
            pcm,
            in_flight: false,
        });
    }
    let _ = ready.send(Ok(()));

    while !stop.load(Ordering::Acquire) {
        let mut submitted = false;
        let has_voices = {
            let guard = state.lock().unwrap_or_else(|e| e.into_inner());
            guard.voices.values().any(|v| !v.paused && !v.finished)
        };

        for buf in &mut buffers {
            if buf.in_flight {
                let done =
                    unsafe { read_volatile(addr_of!((*buf.header).dwFlags)) & WHDR_DONE != 0 };
                if !done {
                    continue;
                }
                buf.in_flight = false;
            }
            if !has_voices {
                continue;
            }
            {
                let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                mix_block(&mut guard, &mut buf.pcm);
            }
            let write_res = unsafe { waveOutWrite(handle, buf.header, header_size) };
            if write_res == 0 {
                buf.in_flight = true;
                submitted = true;
            }
        }
        if !submitted {
            std::thread::sleep(Duration::from_millis(if has_voices { 4 } else { 10 }));
        }
    }

    unsafe {
        waveOutReset(handle);
        let mut all_unprepared = true;
        for buf in buffers {
            if waveOutUnprepareHeader(handle, buf.header, header_size) == 0 {
                drop(Box::from_raw(buf.header));
            } else {
                all_unprepared = false;
                std::mem::forget(buf.pcm);
            }
        }
        if all_unprepared {
            waveOutClose(handle);
        } else {
            let _ = waveOutClose(handle);
        }
    }
}

impl Audio {
    fn ensure_mixer(&mut self) -> io::Result<&Arc<Mutex<MixerState>>> {
        if self.mixer.is_none() {
            self.mixer = Some(Mixer::start(self.muted)?);
        }
        Ok(&self.mixer.as_ref().unwrap().state)
    }

    fn with_mixer(&self, f: impl FnOnce(&mut MixerState)) {
        if let Some(mixer) = &self.mixer {
            let mut guard = mixer.state.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut guard);
        }
    }

    /// Play the embedded audio track of a non-looping movie (e.g. Circle Logo / Title Intro WMV).
    /// Silently does nothing if the movie has no audio stream.
    pub fn play_movie_audio(&mut self, track: &str, bytes: Vec<u8>, volume: i32) {
        self.stop_track(track);
        let (send, receive) = mpsc::channel();
        let label = track.to_owned();
        std::thread::spawn(move || {
            let result = decode_format(&bytes, "asf", true)
                .map_err(|error| io::Error::other(format!("{label}: {error}")));
            let _ = send.send(result);
        });
        self.tracks.insert(
            track.to_owned(),
            Track {
                playing: false,
                decoded: Some(receive),
                start: Instant::now(),
                looping: false,
                volume: volume.clamp(0, 1000) as u32,
                fade: None,
                paused: false,
                offset_ms: 0,
            },
        );
    }

    pub fn stop_track(&mut self, track: &str) {
        self.tracks.remove(track);
        self.with_mixer(|state| {
            state.voices.remove(track);
        });
    }

    pub fn dispatch(&mut self, event: AudioEvent, read: impl FnOnce(&str) -> io::Result<Vec<u8>>) {
        match event {
            AudioEvent::Restore {
                track,
                path,
                looping,
                volume,
                position,
                paused,
            } => {
                self.dispatch(
                    AudioEvent::Play {
                        track: track.clone(),
                        path,
                        looping,
                        volume,
                        delay: 0,
                        paused,
                    },
                    read,
                );
                if let Some(active) = self.tracks.get_mut(&track) {
                    active.offset_ms = position;
                }
            }
            AudioEvent::Rename { track, name } => {
                if track != name {
                    if let Some(active) = self.tracks.remove(&track) {
                        self.tracks.insert(name.clone(), active);
                    }
                    if let Some(recipe) = self.recipes.remove(&track) {
                        self.recipes.insert(name.clone(), recipe);
                    }
                    self.with_mixer(|state| {
                        if let Some(voice) = state.voices.remove(&track) {
                            state.voices.insert(name, voice);
                        }
                    });
                }
            }
            AudioEvent::Play {
                track,
                path,
                looping,
                volume,
                delay,
                paused,
            } => {
                self.recipes
                    .insert(track.clone(), (path.clone(), looping, volume));
                let bytes = match read(&path) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        let _ = writeln!(io::stderr(), "Audio {path}: {error}");
                        return;
                    }
                };
                self.with_mixer(|state| {
                    state.voices.remove(&track);
                });
                let (send, receive) = mpsc::channel();
                std::thread::spawn(move || {
                    let result = decode_format(&bytes, "ogg", false)
                        .map_err(|error| io::Error::other(format!("{path}: {error}")));
                    let _ = send.send(result);
                });
                self.tracks.insert(
                    track,
                    Track {
                        playing: false,
                        decoded: Some(receive),
                        start: Instant::now() + Duration::from_millis(delay.into()),
                        looping,
                        volume: volume.clamp(0, 1000) as u32,
                        fade: None,
                        paused,
                        offset_ms: 0,
                    },
                );
            }
            AudioEvent::Pause { track, paused } => {
                if !paused
                    && !self.tracks.contains_key(&track)
                    && let Some((path, looping, volume)) = self.recipes.get(&track).cloned()
                {
                    self.dispatch(
                        AudioEvent::Play {
                            track,
                            path,
                            looping,
                            volume,
                            delay: 0,
                            paused: false,
                        },
                        read,
                    );
                    return;
                }
                if let Some(active) = self.tracks.get_mut(&track) {
                    active.paused = paused;
                    self.with_mixer(|state| {
                        if let Some(voice) = state.voices.get_mut(&track) {
                            voice.paused = paused;
                        }
                    });
                }
            }
            AudioEvent::Stop { track, millis } => {
                if millis == 0 {
                    self.stop_track(&track);
                } else if let Some(track) = self.tracks.get_mut(&track) {
                    track.fade(0, millis, true);
                }
            }
            AudioEvent::Volume {
                track,
                value,
                millis,
            } => {
                if let Some(recipe) = self.recipes.get_mut(&track) {
                    recipe.2 = value;
                }
                if let Some(active) = self.tracks.get_mut(&track) {
                    let target = value.clamp(0, 1000) as u32;
                    if millis == 0 {
                        active.fade = None;
                        active.volume = target;
                        self.with_mixer(|state| {
                            if let Some(voice) = state.voices.get_mut(&track) {
                                voice.target_vol = target;
                            }
                        });
                    } else {
                        active.fade(target, millis, false);
                    }
                }
            }
        }
    }

    pub fn set_muted(&mut self, muted: bool) {
        if self.muted == muted {
            return;
        }
        self.muted = muted;
        self.with_mixer(|state| {
            state.muted = muted;
        });
    }

    pub fn tick(&mut self, mut feedback: impl FnMut(&str, u32, bool)) {
        let now = Instant::now();
        let mut newly_ready: Vec<(String, Voice)> = Vec::new();
        let mut volume_updates: Vec<(String, u32)> = Vec::new();
        let mut removed: Vec<String> = Vec::new();
        let mut finished_names: Vec<(String, u32)> = Vec::new();

        // Snapshot current mixer voice states once to avoid nested locks.
        let mut voice_status: HashMap<String, (u32, bool)> = HashMap::new();
        if let Some(mixer) = &self.mixer {
            let guard = mixer.state.lock().unwrap_or_else(|e| e.into_inner());
            for (name, voice) in &guard.voices {
                voice_status.insert(name.clone(), (voice.position_ms(), voice.finished));
            }
        }

        self.tracks.retain(|name, track| {
            if let Some(fade) = &track.fade {
                let elapsed = fade.start.elapsed().as_millis().min(fade.duration.into()) as u32;
                let remaining = fade.duration - elapsed;
                let volume = if remaining == 0 {
                    fade.to
                } else {
                    ((u64::from(fade.from) * u64::from(remaining)
                        + u64::from(fade.to) * u64::from(elapsed))
                        / u64::from(fade.duration)) as u32
                };
                if remaining == 0 {
                    if fade.stop {
                        removed.push(name.clone());
                        let pos = voice_status.get(name).map_or(track.offset_ms, |&(p, _)| p);
                        finished_names.push((name.clone(), pos));
                        return false;
                    }
                    track.fade = None;
                }
                if volume != track.volume {
                    track.volume = volume;
                    if track.playing {
                        volume_updates.push((name.clone(), volume));
                    }
                }
            }
            if track.paused {
                let pos = voice_status.get(name).map_or(track.offset_ms, |&(p, _)| p);
                feedback(name, pos, false);
                return true;
            }
            if track.playing {
                if let Some(&(pos, finished)) = voice_status.get(name) {
                    feedback(name, pos, finished);
                    if finished {
                        removed.push(name.clone());
                    }
                    return !finished;
                }
                feedback(name, track.offset_ms, true);
                return false;
            }
            if now < track.start {
                feedback(name, track.offset_ms, false);
                return true;
            }
            if let Some(decoded) = &track.decoded {
                match decoded.try_recv() {
                    Ok(Ok(samples)) => {
                        track.decoded = None;
                        if samples.is_empty() {
                            feedback(name, track.offset_ms, true);
                            return false;
                        }
                        let voice = Voice::new(
                            samples,
                            track.looping,
                            track.volume,
                            track.offset_ms,
                            track.paused,
                        );
                        let pos = voice.position_ms();
                        if voice.finished {
                            feedback(name, pos, true);
                            return false;
                        }
                        track.playing = true;
                        newly_ready.push((name.clone(), voice));
                        feedback(name, pos, false);
                        return true;
                    }
                    Ok(Err(error)) => {
                        track.decoded = None;
                        let _ = writeln!(io::stderr(), "Audio {name}: {error}");
                        feedback(name, 0, true);
                        return false;
                    }
                    Err(TryRecvError::Empty) => {
                        feedback(name, track.offset_ms, false);
                        return true;
                    }
                    Err(TryRecvError::Disconnected) => {
                        feedback(name, track.offset_ms, true);
                        return false;
                    }
                }
            }
            feedback(name, track.offset_ms, false);
            true
        });

        for (name, pos) in finished_names {
            feedback(&name, pos, true);
        }

        if !newly_ready.is_empty() {
            match self.ensure_mixer() {
                Ok(state) => {
                    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
                    for (name, voice) in newly_ready {
                        guard.voices.insert(name, voice);
                    }
                    for (name, vol) in volume_updates {
                        if let Some(voice) = guard.voices.get_mut(&name) {
                            voice.target_vol = vol;
                        }
                    }
                    for name in removed {
                        guard.voices.remove(&name);
                    }
                }
                Err(error) => {
                    let _ = writeln!(io::stderr(), "Audio mixer: {error}");
                    for (name, _) in newly_ready {
                        self.tracks.remove(&name);
                    }
                }
            }
        } else if !volume_updates.is_empty() || !removed.is_empty() {
            self.with_mixer(|state| {
                for (name, vol) in volume_updates {
                    if let Some(voice) = state.voices.get_mut(&name) {
                        voice.target_vol = vol;
                    }
                }
                for name in removed {
                    state.voices.remove(&name);
                }
            });
        }
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
        self.recipes.clear();
        self.with_mixer(|state| {
            state.voices.clear();
        });
    }

    pub fn stop_loops(&mut self) {
        let mut to_remove = Vec::new();
        self.tracks.retain(|name, track| {
            if track.looping {
                to_remove.push(name.clone());
                false
            } else {
                true
            }
        });
        if !to_remove.is_empty() {
            self.with_mixer(|state| {
                for name in to_remove {
                    state.voices.remove(&name);
                }
            });
        }
    }
}

impl Track {
    fn fade(&mut self, to: u32, duration: u32, stop: bool) {
        self.fade = Some(Fade {
            start: Instant::now(),
            duration,
            from: self.volume,
            to,
            stop,
        });
    }
}

fn decode_format(bytes: &[u8], format: &str, allow_empty: bool) -> io::Result<Vec<i16>> {
    let mut command = ffmpeg_command(format);
    if format == "asf" {
        // Several WMVs have backwards audio timestamps. The mixer consumes
        // consecutive PCM frames, so use the decoded sample count as its clock.
        command.args(["-af", "asetpts=N/SR/TB"]);
    }
    let mut child = command
        .args([
            "-vn", "-ar", "44100", "-ac", "2", "-t", "600", "-f", "s16le", "pipe:1",
        ])
        .stderr(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().expect("piped audio input");
    let output = std::thread::scope(|scope| {
        scope.spawn(move || {
            let _ = input.write_all(bytes);
        });
        child.wait_with_output()
    })?;
    if !output.status.success() || output.stdout.is_empty() || output.stdout.len() % 4 != 0 {
        if allow_empty {
            return Ok(Vec::new());
        }
        return Err(io::Error::other(format!(
            "FFmpeg could not decode {format} audio: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let samples = output
        .stdout
        .chunks_exact(2)
        .map(|chunk| i16::from_le_bytes([chunk[0], chunk[1]]))
        .collect();
    Ok(samples)
}

fn check(stage: &str, code: u32) -> io::Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!("WinMM {stage} failed ({code})")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn software_mixer_scales_independently_clamps_and_loops() {
        let mut state = MixerState::default();
        // Voice A: 4 frames of +20_000 at 50% volume, looping
        state.voices.insert(
            "bgm".into(),
            Voice::new(vec![20_000; 8], true, 500, 0, false),
        );
        // Voice B: 2 frames of +30_000 at 100% volume, one-shot
        state.voices.insert(
            "se".into(),
            Voice::new(vec![30_000; 4], false, 1000, 0, false),
        );
        let mut out = vec![0i16; 6 * 2];
        mix_block(&mut state, &mut out);
        // First 2 frames: 10_000 + 30_000 = 40_000 -> clamped to i16::MAX (32_767)
        assert_eq!(out[0], i16::MAX);
        assert_eq!(out[3], i16::MAX);
        // Remaining 4 frames: SE finished, BGM alone at 10_000
        assert_eq!(out[4], 10_000);
        assert_eq!(out[11], 10_000);
        assert!(state.voices["se"].finished);
        assert!(!state.voices["bgm"].finished);
        assert_eq!(state.voices["bgm"].frame_pos, 2);

        // Muted outputs silence while still advancing playback cursors.
        state.muted = true;
        mix_block(&mut state, &mut out);
        assert!(out.iter().all(|&s| s == 0));
        assert_eq!(state.voices["bgm"].frame_pos, 0);
    }
}
