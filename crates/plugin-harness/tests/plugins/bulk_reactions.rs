use std::time::Duration;

use plugin_harness::{
   Api,
   Message,
   Method,
   scenario,
};
use serde::Serialize;

const WORK: Duration = Duration::from_secs(4);

fn history(after: u64) -> Api {
   Api::Other {
      method: Method::Get,
      path:   format!("/channels/1/messages?after={after}&limit=100"),
   }
}

fn react(message: u64) -> Api {
   Api::React {
      channel: 1,
      message,
      emoji: "👍".to_owned(),
      burst: false,
   }
}

scenario!(reacts_from_the_picked_message_on, |app| {
   app.answer(history(99), 200, &[Message::new(101), Message::new(100)]);
   app.answer(history(101), 200, &[(); 0]);
   app.reply(react(100), 204);
   app.reply(react(101), 204);

   app.action().press_row(0, &Message::new(100));
   app.elapse(WORK);

   assert_eq!(app.requests(), [
      history(99),
      react(100),
      react(101),
      history(101)
   ]);
   assert_eq!(app.toasts().last().unwrap(), "Added 2 reactions");
});

#[derive(Serialize)]
struct Reacted {
   id:        String,
   reactions: [Reaction; 2],
}

#[derive(Serialize)]
struct Reaction {
   me:    bool,
   emoji: Emoji,
}

#[derive(Serialize)]
struct Emoji {
   id:   Option<String>,
   name: &'static str,
}

scenario!(removes_only_my_own_reaction, |app| {
   let reaction = |me, name| {
      Reaction {
         me,
         emoji: Emoji { id: None, name },
      }
   };
   let message = Reacted {
      id:        "100".to_owned(),
      reactions: [reaction(true, "👍"), reaction(false, "🔥")],
   };
   let remove = Api::Other {
      method: Method::Delete,
      path:   "/channels/1/messages/100/reactions/%F0%9F%91%8D/@me".to_owned(),
   };
   app.answer(history(99), 200, &[message]);
   app.answer(history(100), 200, &[(); 0]);
   app.reply(remove.clone(), 204);

   app.action().press_row(1, &Message::new(100));
   app.elapse(WORK);

   assert_eq!(app.requests(), [history(99), remove, history(100)]);
   assert_eq!(app.toasts().last().unwrap(), "Removed 1 reactions");
});
