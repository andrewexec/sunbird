use crate::{
   Mode,
   Options,
   sunbird::plugin::host::local_offset,
};

const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
const DAY_MS: i64 = 86_400_000;

#[derive(Clone, PartialEq, Eq)]
pub enum Act {
   Delete,
   Strip,
   Replace(String),
}

impl Act {
   pub const fn done(&self) -> &'static str {
      match self {
         Self::Delete => "Deleted",
         Self::Strip => "Stripped",
         Self::Replace(_) => "Edited",
      }
   }
}

#[derive(Clone)]
pub struct Filter {
   pub act:        Act,
   pub contains:   String,
   pub has:        Option<&'static str>,
   pub min_id:     Option<u64>,
   pub max_id:     Option<u64>,
   pub keep_pinned: bool,
   pub keep_files: bool,
}

fn days(year: i64, month: i64, day: i64) -> i64 {
   let year = year - i64::from(month <= 2);
   let era = year.div_euclid(400);
   let of_era = year - era * 400;
   let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn snowflake(date: &str, days_after: i64) -> Result<Option<u64>, String> {
   let date = date.trim();
   if date.is_empty() {
      return Ok(None);
   }
   let wrong = || format!("\"{date}\" is not a date like 2026-01-31");
   let mut parts = date.split('-').map(|part| part.parse::<i64>().ok());
   let (Some(Some(year)), Some(Some(month)), Some(Some(day)), None) =
      (parts.next(), parts.next(), parts.next(), parts.next())
   else {
      return Err(wrong());
   };
   if !(2015..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
      return Err(wrong());
   }
   let utc = (days(year, month, day) + days_after) * DAY_MS;
   let offset = u64::try_from(utc)
      .ok()
      .and_then(local_offset)
      .map_or(0, |seconds| i64::from(seconds) * 1000);
   let since = u64::try_from(utc - offset - DISCORD_EPOCH_MS).unwrap_or_default();
   Ok(Some(since << 22))
}

impl Options {
   pub fn filter() -> Result<Filter, String> {
      let options = Self::load();
      let act = match options.mode {
         Mode::Delete => Act::Delete,
         Mode::Strip => Act::Strip,
         Mode::Replace if options.replacement.trim().is_empty() => {
            return Err("Set the replacement text first".to_owned());
         },
         Mode::Replace => Act::Replace(options.replacement),
      };
      Ok(Filter {
         has: options
            .has
            .query()
            .or_else(|| (act == Act::Strip).then_some("file")),
         act,
         contains: options.contains.trim().to_owned(),
         min_id: snowflake(&options.from, 0)?,
         max_id: snowflake(&options.to, 1)?,
         keep_pinned: options.keep_pinned,
         keep_files: options.keep_files,
      })
   }

   pub fn verb() -> &'static str {
      match Self::load().mode {
         Mode::Delete => "Delete",
         Mode::Strip => "Strip",
         Mode::Replace => "Edit",
      }
   }
}
