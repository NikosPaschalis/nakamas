//! CPAL streams run on the GUI owner thread. WebRTC delivers frames to bounded
//! per-link queues. The output callback never waits on the network.
use bytes::Bytes;
use cpal::{
    Device, FromSample, Sample, SizedSample, Stream, StreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use opus::{Application, Channels, Encoder};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
};
use tokio::sync::mpsc::Sender;
#[derive(Default)]
pub struct Mixer {
    lanes: Mutex<HashMap<u64, VecDeque<f32>>>,
    pub deafen: AtomicBool,
    pub transmit: AtomicBool,
    pub last_reported: AtomicBool,
    #[cfg(windows)]
    pub key: AtomicU32,
    pub fault: AtomicBool,
    pub level: AtomicU32,
}
impl Mixer {
    pub fn add(&self, id: u64) {
        self.lanes.lock().unwrap().entry(id).or_default();
    }
    pub fn remove(&self, id: u64) {
        self.lanes.lock().unwrap().remove(&id);
    }
    pub fn push(&self, id: u64, pcm: &[f32]) {
        if self.deafen.load(Relaxed) {
            return;
        }
        if let Some(q) = self.lanes.lock().unwrap().get_mut(&id) {
            if q.len() > 5760 {
                q.clear()
            }
            q.extend(pcm);
        }
    }
    pub fn mix(&self, out: &mut [f32]) {
        out.fill(0.);
        if let Ok(mut lanes) = self.lanes.try_lock() {
            for q in lanes.values_mut() {
                if self.deafen.load(Relaxed) {
                    q.clear();
                    continue;
                }
                for v in out.iter_mut() {
                    if let Some(x) = q.pop_front() {
                        *v += x
                    } else {
                        break;
                    }
                }
            }
        }
        for x in out {
            *x = x.clamp(-1., 1.)
        }
    }
    pub fn allowed(&self) -> bool {
        #[cfg(windows)]
        {
            let key = self.key.load(Relaxed);
            if key != 0 && !crate::windows::held(key as i32) {
                return false;
            }
        }
        self.transmit.load(Relaxed) && !self.deafen.load(Relaxed) && !self.fault.load(Relaxed)
    }
    fn fail(&self) {
        self.fault.store(true, Relaxed);
        self.transmit.store(false, Relaxed);
    }
}
pub fn encoder() -> Result<Encoder, opus::Error> {
    let mut e = Encoder::new(48000, Channels::Mono, Application::Voip)?;
    e.set_bitrate(opus::Bitrate::Bits(32000))?;
    Ok(e)
}
pub fn peak(buf: &[f32]) -> u32 {
    (buf.iter().fold(0f32, |a, x| a.max(x.abs())) * 100.).min(100.) as u32
}
fn input<T: SizedSample>(
    d: &Device,
    c: &StreamConfig,
    m: Arc<Mixer>,
    tx: Sender<Bytes>,
) -> Option<Stream>
where
    f32: FromSample<T>,
{
    let mut enc = encoder().ok()?;
    let (ch, rate) = (c.channels as usize, c.sample_rate.0);
    let err = m.clone();
    let mut accum = 0u32;
    let mut pcm = [0f32; 960];
    let mut n = 0;
    d.build_input_stream(
        c,
        move |data: &[T], _| {
            if !m.allowed() {
                n = 0;
                m.level.store(0, Relaxed);
                return;
            }
            for frame in data.chunks_exact(ch) {
                let mono = frame.iter().map(|x| f32::from_sample(*x)).sum::<f32>() / (ch as f32);
                accum += 48000;
                while accum >= rate {
                    accum -= rate;
                    pcm[n] = mono;
                    n += 1;
                    if n == 960 {
                        n = 0;
                        m.level.store(peak(&pcm), Relaxed);
                        let mut packet = [0u8; 1275];
                        if let Ok(len) = enc.encode_float(&pcm, &mut packet) {
                            let _ = tx.try_send(Bytes::copy_from_slice(&packet[..len]));
                        } else {
                            m.fail();
                            return;
                        }
                    }
                }
            }
        },
        move |_| err.fail(),
        None,
    )
    .ok()
}
fn output<T: SizedSample + FromSample<f32>>(
    d: &Device,
    c: &StreamConfig,
    m: Arc<Mixer>,
) -> Option<Stream> {
    let (ch, rate) = (c.channels as usize, c.sample_rate.0);
    let err = m.clone();
    let mut accum = 0;
    let mut last = 0f32;
    let mut buf = Vec::with_capacity(8192);
    d.build_output_stream(
        c,
        move |out: &mut [T], _| {
            let needed = ((out.len() / ch) as u64 * 48000 + accum as u64) / rate as u64;
            buf.resize(needed as usize, 0.);
            m.mix(&mut buf);
            let mut i = 0;
            for frame in out.chunks_exact_mut(ch) {
                accum += 48000;
                while accum >= rate {
                    last = buf[i];
                    i += 1;
                    accum -= rate
                }
                frame.fill(T::from_sample(last));
            }
        },
        move |_| err.fail(),
        None,
    )
    .ok()
}
pub fn open(m: Arc<Mixer>, tx: Sender<Bytes>) -> (Option<Stream>, Option<Stream>) {
    let host = cpal::default_host();
    macro_rules! start{($d:expr,$def:ident,$f:ident $(,$arg:expr)*)=>{(||{
  let d=$d?;let fmt=d.$def().ok()?;let c=fmt.config();
  use cpal::SampleFormat::*;
  let s=match fmt.sample_format(){
   F32=>$f::<f32>(&d,&c,m.clone() $(,$arg)*),
   I16=>$f::<i16>(&d,&c,m.clone() $(,$arg)*),
   I32=>$f::<i32>(&d,&c,m.clone() $(,$arg)*),
   U16=>$f::<u16>(&d,&c,m.clone() $(,$arg)*),
   _=>None,
  }?;s.play().ok()?;Some(s)
 })()} }
    let speakers = start!(host.default_output_device(), default_output_config, output);
    let mic = start!(host.default_input_device(), default_input_config, input, tx);
    (mic, speakers)
}
