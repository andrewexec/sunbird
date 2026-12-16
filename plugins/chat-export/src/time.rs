pub const EPOCH_MS: u64 = 1_420_070_400_000;
const DAY_S: i64 = 86_400;

#[derive(Clone, Copy)]
pub enum Style {
   Iso,
   DayFirst,
   MonthFirst,
}

pub const fn of_id(id: u64) -> u64 {
   (id >> 22) + EPOCH_MS
}

pub const fn snowflake(ms: u64) -> u64 {
   ms.saturating_sub(EPOCH_MS) << 22
}

fn days(year: i64, month: i64, day: i64) -> i64 {
   let year = year - i64::from(month <= 2);
   let era = year.div_euclid(400);
   let of_era = year - era * 400;
   let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn civil(days: i64) -> (i64, i64, i64) {
   let days = days + 719_468;
   let era = days.div_euclid(146_097);
   let of_era = days - era * 146_097;
   let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
   let of_year = of_era - (365 * year + year / 4 - year / 100);
   let shifted = (5 * of_year + 2) / 153;
   let day = of_year - (153 * shifted + 2) / 5 + 1;
   let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
   (year + era * 400 + i64::from(month <= 2), month, day)
}

pub fn format(ms: u64, offset: i32, style: Style) -> String {
   let seconds = i64::try_from(ms / 1000).unwrap_or_default() + i64::from(offset);
   let (year, month, day) = civil(seconds.div_euclid(DAY_S));
   let rest = seconds.rem_euclid(DAY_S);
   let (hour, minute) = (rest / 3600, rest / 60 % 60);
   match style {
      Style::Iso => format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}"),
      Style::DayFirst => format!("{day:02}/{month:02}/{year:04} {hour:02}:{minute:02}"),
      Style::MonthFirst => {
         let half = if hour < 12 { "AM" } else { "PM" };
         let hour = (hour + 11) % 12 + 1;
         format!("{month:02}/{day:02}/{year:04} {hour}:{minute:02} {half}")
      },
   }
}

pub fn parse(text: &str) -> Option<u64> {
   let (date, clock) = text
      .trim()
      .split_once(' ')
      .unwrap_or((text.trim(), "00:00"));
   let number = |part: Option<&str>| part?.trim().parse::<i64>().ok();
   let mut date = date.split('-');
   let (year, month, day) = (
      number(date.next())?,
      number(date.next())?,
      number(date.next())?,
   );
   let (hour, minute) = clock.trim().split_once(':')?;
   let (hour, minute) = (number(Some(hour))?, number(Some(minute))?);
   let fits = (2015..=9999).contains(&year)
      && (1..=12).contains(&month)
      && (1..=31).contains(&day)
      && (0..24).contains(&hour)
      && (0..60).contains(&minute);
   if !fits || date.next().is_some() {
      return None;
   }
   let seconds = days(year, month, day) * DAY_S + hour * 3600 + minute * 60;
   u64::try_from(seconds * 1000).ok()
}
