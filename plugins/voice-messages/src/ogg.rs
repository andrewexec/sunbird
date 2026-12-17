const RATE: f64 = 48_000.0;

pub struct Voice {
   pub seconds:  f64,
   pub waveform: String,
}

struct Page<'a> {
   granule: u64,
   lacing:  &'a [u8],
   rest:    &'a [u8],
}

fn page(bytes: &[u8]) -> Option<(Page<'_>, &[u8])> {
   let header = bytes.get(..27)?;
   if !header.starts_with(b"OggS") {
      return None;
   }
   let granule = u64::from_le_bytes(header[6..14].try_into().ok()?);
   let lacing = bytes.get(27..27 + usize::from(header[26]))?;
   let size = lacing.iter().map(|&part| usize::from(part)).sum::<usize>();
   let start = 27 + lacing.len();
   let rest = bytes.get(start..start + size)?;
   Some((
      Page {
         granule,
         lacing,
         rest,
      },
      &bytes[start + size..],
   ))
}

fn base64(bytes: &[u8]) -> String {
   const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
   let mut out = String::new();
   for chunk in bytes.chunks(3) {
      let mut group = [0; 4];
      group[1..=chunk.len()].copy_from_slice(chunk);
      let group = u32::from_be_bytes(group);
      for index in 0..4 {
         if index <= chunk.len() {
            out.push(char::from(LETTERS[(group >> (18 - 6 * index) & 63) as usize]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

pub fn waveform(packets: &[usize], seconds: f64) -> String {
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped to 32..=256"
   )]
   let count = (seconds * 10.0).clamp(32.0, 256.0) as usize;
   let loudest = packets.iter().copied().max().unwrap_or(1).max(1);
   let bins = (0..count)
      .map(|bin| {
         let from = bin * packets.len() / count;
         let to = ((bin + 1) * packets.len() / count)
            .max(from + 1)
            .min(packets.len());
         let slice = &packets[from..to];
         let mean = slice.iter().sum::<usize>() / slice.len().max(1);
         u8::try_from(mean * 255 / loudest).unwrap_or(u8::MAX)
      })
      .collect::<Vec<_>>();
   base64(&bins)
}

pub fn read(bytes: &[u8]) -> Option<Voice> {
   let (first, _) = page(bytes)?;
   let head = first.rest.strip_prefix(b"OpusHead")?;
   let skip = u64::from(u16::from_le_bytes(head.get(2..4)?.try_into().ok()?));
   let (mut bytes, mut granule, mut open) = (bytes, 0, 0);
   let mut packets = Vec::new();
   while let Some((page, rest)) = page(bytes) {
      for &part in page.lacing {
         open += usize::from(part);
         if part < u8::MAX {
            packets.push(open);
            open = 0;
         }
      }
      if page.granule != u64::MAX {
         granule = page.granule;
      }
      bytes = rest;
   }
   let audio = packets.get(2..).filter(|audio| !audio.is_empty())?;
   let samples = u32::try_from(granule.checked_sub(skip)?).ok()?;
   let seconds = f64::from(samples) / RATE;
   (seconds > 0.0).then(|| {
      Voice {
         seconds,
         waveform: waveform(audio, seconds),
      }
   })
}
