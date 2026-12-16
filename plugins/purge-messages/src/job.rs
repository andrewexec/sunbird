use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::VecDeque,
};

use crate::sunbird::plugin::{
   host::{
      current_user,
      sleep,
   },
   log::{
      Level,
      write,
   },
   ui::toast,
};

use crate::{
   Options,
   options::Filter,
   search::{
      Page,
      Scope,
      change,
      expand,
      search,
   },
};

const GAP_MS: u32 = 1200;
const PAUSE_POLL_MS: u32 = 500;
const PROGRESS_EVERY: u64 = 50;

thread_local! {
   static QUEUE: RefCell<VecDeque<Scope>> = const { RefCell::new(VecDeque::new()) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static PAUSED: Cell<bool> = const { Cell::new(false) };
   static STOP: Cell<bool> = const { Cell::new(false) };
}

pub fn busy() -> bool {
   BUSY.get()
}

pub fn paused() -> bool {
   PAUSED.get()
}

pub fn toggle_pause() {
   PAUSED.set(!PAUSED.get());
   toast(if PAUSED.get() {
      "Purge paused"
   } else {
      "Purge resumed"
   });
}

pub fn stop() {
   STOP.set(true);
   QUEUE.with_borrow_mut(VecDeque::clear);
   toast("Stopping the purge");
}

pub async fn count(scope: Scope) {
   match first_pages(scope).await {
      Ok((_, _, pages)) => toast(&format!("{} of your messages match", total(&pages))),
      Err(why) => toast(&format!("Purge: {why}")),
   }
}

type Pages = Vec<(Scope, Page)>;

async fn first_pages(scope: Scope) -> Result<(u64, Filter, Pages), String> {
   let me = current_user().ok_or("not signed in yet")?;
   let filter = Options::filter()?;
   let mut pages = Vec::new();
   for scope in expand(scope).await? {
      let page = search(&scope, me, &filter, None).await?;
      pages.push((scope, page));
   }
   Ok((me, filter, pages))
}

fn total(pages: &Pages) -> u64 {
   pages.iter().map(|(_, page)| page.total).sum()
}

pub async fn start(scope: Scope) {
   QUEUE.with_borrow_mut(|queue| queue.push_back(scope));
   if BUSY.replace(true) {
      toast("Added to the purge queue");
      return;
   }
   STOP.set(false);
   PAUSED.set(false);
   while let Some(scope) = QUEUE.with_borrow_mut(VecDeque::pop_front) {
      run(scope).await;
   }
   BUSY.set(false);
}

#[derive(Default)]
struct Tally {
   changed: u64,
   refused: u64,
}

impl Tally {
   fn summary(&self, filter: &Filter) -> String {
      let refused = match self.refused {
         0 => String::new(),
         refused => format!(", Discord refused {refused}"),
      };
      format!("{} {}{refused}", filter.act.done(), self.changed)
   }
}

async fn run(scope: Scope) {
   let (me, filter, pages) = match first_pages(scope).await {
      Ok(first) => first,
      Err(why) => {
         toast(&format!("Purge: {why}"));
         return;
      },
   };
   let total = total(&pages);
   if total == 0 {
      toast("Purge: nothing matches");
      return;
   }
   toast(&format!("Purging, {total} messages match"));
   let mut tally = Tally::default();
   let mut ended = Ok(());
   for (scope, page) in pages {
      ended = work(&scope, me, &filter, page, &mut tally).await;
      if ended.is_err() || STOP.get() {
         break;
      }
   }
   let summary = tally.summary(&filter);
   toast(&match ended {
      Ok(()) if STOP.get() => format!("Purge stopped. {summary}"),
      Ok(()) => format!("Purge done. {summary}"),
      Err(why) => {
         write(Level::Warn, &format!("purge-messages: {why}"));
         format!("Purge failed: {why}. {summary}")
      },
   });
}

async fn work(
   scope: &Scope,
   me: u64,
   filter: &Filter,
   mut page: Page,
   tally: &mut Tally,
) -> Result<(), String> {
   loop {
      for found in page.mine.iter().filter(|found| found.wanted(filter)) {
         while PAUSED.get() && !STOP.get() {
            sleep(PAUSE_POLL_MS).await;
         }
         if STOP.get() || current_user() != Some(me) {
            return Ok(());
         }
         if change(found, &filter.act).await? {
            tally.changed += 1;
            if tally.changed.is_multiple_of(PROGRESS_EVERY) {
               toast(&format!("Purging: {}", tally.summary(filter)));
            }
         } else {
            tally.refused += 1;
         }
         sleep(GAP_MS).await;
      }
      let Some(oldest) = page.oldest else {
         return Ok(());
      };
      if STOP.get() {
         return Ok(());
      }
      page = search(scope, me, filter, Some(oldest)).await?;
   }
}
