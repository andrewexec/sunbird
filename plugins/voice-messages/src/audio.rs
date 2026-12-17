use std::io::Cursor;

use symphonia::core::{
   codecs::audio::AudioDecoderOptions,
   formats::{
      FormatOptions,
      TrackType,
      probe::Hint,
   },
   io::MediaSourceStream,
   meta::MetadataOptions,
};

use crate::ogg::{
   self,
   Voice,
};

const MAX_PACKETS: usize = 1_000_000;
const MAX_SECONDS: u64 = 24 * 60 * 60;

pub fn read(bytes: &[u8], filename: &str) -> Option<Voice> {
   let source = MediaSourceStream::new(Box::new(Cursor::new(bytes)), Default::default());
   let mut hint = Hint::new();
   if let Some((_, extension)) = filename.rsplit_once('.')
      && !extension.is_empty()
      && extension.len() <= 8
      && extension.bytes().all(|byte| byte.is_ascii_alphanumeric())
   {
      hint.with_extension(extension);
   }

   let mut format = symphonia::default::get_probe()
      .probe(
         &hint,
         source,
         FormatOptions::default(),
         MetadataOptions::default(),
      )
      .ok()?;

   let (track_id, mut decoder) = {
      let track = format.default_track(TrackType::Audio)?;
      let params = track.codec_params.as_ref()?.audio()?;
      let decoder = symphonia::default::get_codecs()
         .make_audio_decoder(params, &AudioDecoderOptions::default())
         .ok()?;
      (track.id, decoder)
   };

   let mut rate = 0u32;
   let mut frames = 0u64;
   let mut levels = Vec::new();
   let mut samples = Vec::new();

   for _ in 0..MAX_PACKETS {
      let Ok(Some(packet)) = format.next_packet() else {
         break;
      };
      if packet.track_id != track_id {
         continue;
      }
      let decoded = match decoder.decode(&packet) {
         Ok(decoded) => decoded,
         Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
         Err(_) => break,
      };
      let spec = decoded.spec();
      if rate == 0 {
         rate = spec.rate();
      }
      let packed = decoded.samples_interleaved();
      if rate == 0 || packed == 0 || decoded.frames() == 0 {
         continue;
      }
      if samples.len() < packed {
         samples.resize(packed, 0.0);
      }
      let slice = &mut samples[..packed];
      decoded.copy_to_slice_interleaved(&mut *slice);

      let energy = slice.iter().map(|sample| sample * sample).sum::<f32>();
      #[expect(
         clippy::cast_possible_truncation,
         clippy::cast_sign_loss,
         reason = "clamped to 0..=255"
      )]
      let level = ((energy / packed as f32).sqrt() * 255.0).clamp(0.0, 255.0).round() as usize;
      levels.push(level);

      frames += decoded.frames() as u64;
      if frames > u64::from(rate) * MAX_SECONDS {
         break;
      }
   }

   if rate == 0 || frames == 0 {
      return None;
   }
   let seconds = frames as f64 / f64::from(rate);
   (seconds > 0.0).then(|| Voice {
      seconds,
      waveform: ogg::waveform(&levels, seconds),
   })
}
