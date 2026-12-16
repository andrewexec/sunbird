use plugin_harness::{
   Api,
   Message,
   Method,
   scenario,
};

fn history(before: &str) -> Api {
   Api::Other {
      method: Method::Get,
      path:   format!("/channels/1/messages?limit=100{before}"),
   }
}

scenario!(counts_the_messages_it_reads, |app| {
   let messages = [
      Message::new(101).saying("see https://example.com/a"),
      Message::new(100).saying("hello"),
   ];
   app.answer(history(""), 200, &messages);
   app.answer(history("&before=100"), 200, &[(); 0]);

   app.action().press(&Message::new(100));

   assert_eq!(app.requests(), [history(""), history("&before=100")]);
   let page = app.page();
   let texts = page.texts();
   assert!(texts.contains(&"2 messages from 1 people"), "{texts:?}");
   assert!(texts.contains(&"example.com: 1"), "{texts:?}");
});
