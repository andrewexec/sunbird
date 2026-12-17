use std::time::Duration;

use plugin_harness::{
   Api,
   Message,
   Method,
   scenario,
};
use serde_json::json;

const WAIT: Duration = Duration::from_secs(2);

scenario!(sends_nothing_when_the_picker_is_cancelled, |app| {
   app.action().press(&Message::new(100).by(app.me()));
   app.elapse(WAIT);

   assert_eq!(app.requests(), []);
});

scenario!(leaves_the_message_alone_when_the_upload_fails, |app| {
   let slot = Api::Other {
      method: Method::Post,
      path:   "/channels/1/attachments".to_owned(),
   };
   app.answer(
      slot.clone(),
      200,
      &json!({"attachments": [{
         "upload_url": "https://127.0.0.1:1/upload",
         "upload_filename": "a/notes.txt",
      }]}),
   );
   app.choose_file("notes.txt", b"hi");

   app.action().press(&Message::new(100).by(app.me()));
   app.elapse(WAIT);

   assert_eq!(app.requests(), [slot]);
   let toast = app.toasts().pop().unwrap();
   assert!(toast.starts_with("Could not add the attachment"), "{toast}");
});
