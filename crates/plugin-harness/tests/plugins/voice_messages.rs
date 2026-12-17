use std::time::Duration;

use phoenix_runtime::MenuTarget;
use plugin_harness::{
   Api,
   App,
   Message,
   Method,
   scenario,
};
use serde_json::{
   Value,
   json,
};

const WAIT: Duration = Duration::from_secs(2);
const SILENCE_MP3: &[u8] = include_bytes!("fixtures/voice_messages_silence.mp3");

fn page(granule: u64, packets: &[&[u8]]) -> Vec<u8> {
   let mut out = b"OggS\0\0".to_vec();
   out.extend(granule.to_le_bytes());
   out.extend([0; 12]);
   out.push(u8::try_from(packets.len()).unwrap());
   out.extend(packets.iter().map(|p| u8::try_from(p.len()).unwrap()));
   out.extend(packets.concat());
   out
}

fn opus() -> Vec<u8> {
   let mut file = page(0, &[b"OpusHead\x01\x01\0\0\x80\xbb\0\0\0\0\0"]);
   file.extend(page(0, &[b"OpusTags"]));
   file.extend(page(48_000, &[&[1; 40], &[2; 20]]));
   file
}

fn wav(frames: usize) -> Vec<u8> {
   let rate = 8_000u32;
   let data = frames * 2;
   let mut out = b"RIFF".to_vec();
   out.extend(u32::try_from(36 + data).unwrap().to_le_bytes());
   out.extend(b"WAVEfmt ");
   out.extend(16u32.to_le_bytes());
   out.extend(1u16.to_le_bytes());
   out.extend(1u16.to_le_bytes());
   out.extend(rate.to_le_bytes());
   out.extend((rate * 2).to_le_bytes());
   out.extend(2u16.to_le_bytes());
   out.extend(16u16.to_le_bytes());
   out.extend(b"data");
   out.extend(u32::try_from(data).unwrap().to_le_bytes());
   for index in 0..frames {
      let sample = if index < frames / 2 { 16_000i16 } else { 2_000i16 };
      out.extend(sample.to_le_bytes());
   }
   out
}

fn aiff(frames: usize) -> Vec<u8> {
   let data = frames * 2;
   let mut out = b"FORM".to_vec();
   out.extend(u32::try_from(4 + 26 + 8 + 8 + data).unwrap().to_be_bytes());
   out.extend(b"AIFFCOMM");
   out.extend(18u32.to_be_bytes());
   out.extend(1u16.to_be_bytes());
   out.extend(u32::try_from(frames).unwrap().to_be_bytes());
   out.extend(16u16.to_be_bytes());
   out.extend([0x40, 0x0b, 0xf4, 0, 0, 0, 0, 0, 0, 0]);
   out.extend(b"SSND");
   out.extend(u32::try_from(8 + data).unwrap().to_be_bytes());
   out.extend(0u32.to_be_bytes());
   out.extend(0u32.to_be_bytes());
   for index in 0..frames {
      let sample = if index < frames / 2 { 20_000i32 } else { -4_000i32 };
      out.extend(i16::try_from(sample).unwrap().to_be_bytes());
   }
   out
}

fn message_body(app: &App) -> Value {
   let line = app
      .trace()
      .into_iter()
      .rev()
      .find(|call| call.starts_with("discord POST /channels/1/messages "))
      .expect("the voice message reached Discord");
   let body = line
      .strip_prefix("discord POST /channels/1/messages ")
      .unwrap();
   serde_json::from_str(body).expect("the message body is JSON")
}

fn send_file(app: &App, filename: &str, bytes: &[u8], seconds: f64) {
   let attachments = Api::Other {
      method: Method::Post,
      path:   "/channels/1/attachments".to_owned(),
   };
   let messages = Api::Other {
      method: Method::Post,
      path:   "/channels/1/messages".to_owned(),
   };
   app.answer(
      attachments.clone(),
      200,
      &json!({"attachments": [{
         "upload_url": "https://upload.test/voice-message",
         "upload_filename": "voice-message.ogg",
      }]}),
   );
   app.web("https://upload.test/voice-message", 200, &());
   app.answer(messages.clone(), 200, &json!({"id": "200"}));
   app.choose_file(filename, bytes);

   app.action().press(&Message::new(100));
   app.elapse(WAIT);

   assert_eq!(app.requests(), [attachments, messages]);
   assert_eq!(app.toasts(), ["Sending voice message"]);

   let body = message_body(app);
   assert_eq!(body["flags"], 8192);
   assert_eq!(body["attachments"][0]["filename"], "voice-message.ogg");
   let sent = body["attachments"][0]["duration_secs"].as_f64().unwrap();
   assert!((sent - seconds).abs() < 0.05, "{filename}: {sent} vs {seconds}");
   let waveform = body["attachments"][0]["waveform"].as_str().unwrap();
   assert_eq!(waveform.len(), 44, "{filename}: {waveform}");
   assert!(
      waveform
         .bytes()
         .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=')),
      "{filename}: {waveform}"
   );
}

scenario!(refuses_a_file_that_is_not_audio, |app| {
   app.choose_file("song.mp3", b"ID3");

   app.action().press(&Message::new(100));
   app.elapse(WAIT);

   assert_eq!(app.requests(), []);
   let toast = app.toasts().pop().unwrap();
   assert!(toast.contains("audio file"), "{toast}");
});

scenario!(sends_an_mp3_file_as_a_voice_message, |app| {
   send_file(app, "voice.mp3", SILENCE_MP3, 17.0 * 576.0 / 8_000.0);
});

scenario!(sends_a_wav_file_as_a_voice_message, |app| {
   let file = wav(4_000);
   send_file(app, "voice.wav", &file, 0.5);
});

scenario!(sends_an_aiff_file_as_a_voice_message, |app| {
   let file = aiff(4_000);
   send_file(app, "voice.aiff", &file, 0.5);
});

scenario!(sends_no_message_when_the_upload_fails, |app| {
   let slot = Api::Other {
      method: Method::Post,
      path:   "/channels/1/attachments".to_owned(),
   };
   app.answer(
      slot.clone(),
      200,
      &json!({"attachments": [{
         "upload_url": "https://127.0.0.1:1/upload",
         "upload_filename": "a/voice-message.ogg",
      }]}),
   );
   app.choose_file("note.ogg", &opus());

   app.action().press(&Message::new(100));
   app.elapse(WAIT);

   assert_eq!(app.requests(), [slot]);
});

scenario!(sends_from_the_attach_menu_to_the_open_channel, |app| {
   let channel = app.dm().open();
   let slot = Api::Other {
      method: Method::Post,
      path:   format!("/channels/{}/attachments", channel.id()),
   };
   app.answer(slot.clone(), 500, &json!({}));
   app.choose_file("note.ogg", &opus());

   app.pick_menu(MenuTarget::Attach, 0, 0);
   app.elapse(WAIT);

   assert_eq!(app.requests(), [slot]);
   assert_eq!(app.recordings(), 0);
});

scenario!(starts_discord_recording_from_the_reply_submenu, |app| {
   app.action().press_row(0, &Message::new(100));
   app.elapse(WAIT);

   assert_eq!(app.recordings(), 1);
   assert_eq!(app.requests(), []);
   assert!(app.toasts().is_empty());
});

scenario!(uploads_the_second_reply_submenu_row, |app| {
   let slot = Api::Other {
      method: Method::Post,
      path:   "/channels/1/attachments".to_owned(),
   };
   app.answer(slot.clone(), 500, &json!({}));
   app.choose_file("note.ogg", &opus());

   app.action().press_row(1, &Message::new(100));
   app.elapse(WAIT);

   assert_eq!(app.recordings(), 0);
   assert_eq!(app.requests(), [slot]);
});
