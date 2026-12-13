//! A number, a percentage and a date as a locale writes them, from the CLDR
//! table `scripts/locale_formats.mjs` writes into `data.rs`.

mod data;

use std::fmt::Write as _;

/// How one locale writes numbers and dates.
pub(crate) struct Locale {
    decimal: &'static str,
    group: &'static str,
    /// Digits in each group past the first three: 2 in Hindi's 1,23,45,678.
    secondary: u8,
    /// How many digits stand before the first separator, at least: 2 in
    /// Spanish, which writes 1234 and 12.345.
    min_grouping: u8,
    minus: &'static str,
    /// Its ten digits, or empty for 0 to 9.
    digits: &'static str,
    /// What comes before and after the number of a percentage.
    percent: (&'static str, &'static str),
    short: &'static [Part],
    long: &'static [Part],
    months: &'static [&'static str; 12],
}

/// One piece of a date pattern.
pub(crate) enum Part {
    Day,
    DayPadded,
    Month,
    MonthPadded,
    MonthName,
    Year,
    YearShort,
    Text(&'static str),
}

/// The calendar fields a date is written from.
pub(crate) struct Day {
    pub year: i64,
    pub month: u32,
    pub day: u32,
}

/// The formats for `tag` (`pt_BR`, `pt-BR`): the tag's own, else its
/// language's, else English's.
pub(crate) fn of(tag: &str) -> &'static Locale {
    let tag = tag.replace('-', "_");
    let language = tag.split('_').next().unwrap_or_default();
    [tag.as_str(), language, "en"]
        .iter()
        .find_map(|want| data::LOCALES.iter().find(|(t, _)| t == want))
        .map_or(&data::LOCALES[0].1, |(_, locale)| locale)
}

impl Locale {
    /// `value` with `decimals` places, its thousands grouped.
    pub(crate) fn number(&self, value: f64, decimals: usize) -> String {
        if !value.is_finite() {
            return value.to_string();
        }
        let shown = format!("{:.*}", decimals, value.abs());
        let negative = value < 0.0 && shown.bytes().any(|b| matches!(b, b'1'..=b'9'));
        let (whole, fraction) = shown.split_once('.').unwrap_or((&shown, ""));
        let mut out = String::new();
        if negative {
            out.push_str(self.minus);
        }
        out.push_str(&self.digits_of(&self.grouped(whole)));
        if !fraction.is_empty() {
            out.push_str(self.decimal);
            out.push_str(&self.digits_of(fraction));
        }
        out
    }

    /// `ratio` as a percentage, 0.5 being 50 %, with `decimals` places.
    pub(crate) fn percent(&self, ratio: f64, decimals: usize) -> String {
        let number = self.number(ratio * 100.0, decimals);
        let (sign, number) = match number.strip_prefix(self.minus) {
            Some(rest) if !self.minus.is_empty() => (self.minus, rest),
            _ => ("", number.as_str()),
        };
        format!("{sign}{}{number}{}", self.percent.0, self.percent.1)
    }

    /// `day` in the locale's short, all-number form, or its long one with
    /// the month named.
    pub(crate) fn date(&self, day: &Day, long: bool) -> String {
        let mut out = String::new();
        for part in if long { self.long } else { self.short } {
            let _ = match part {
                Part::Day => write!(out, "{}", day.day),
                Part::DayPadded => write!(out, "{:02}", day.day),
                Part::Month => write!(out, "{}", day.month),
                Part::MonthPadded => write!(out, "{:02}", day.month),
                Part::Year => write!(out, "{}", day.year),
                Part::YearShort => write!(out, "{:02}", day.year.rem_euclid(100)),
                Part::MonthName => {
                    let at = day.month.clamp(1, 12) as usize - 1;
                    write!(out, "{}", self.months[at])
                }
                Part::Text(text) => {
                    out.push_str(text);
                    Ok(())
                }
            };
        }
        self.digits_of(&out)
    }

    fn grouped(&self, whole: &str) -> String {
        let len = whole.len();
        if self.group.is_empty() || len < 3 + usize::from(self.min_grouping) {
            return whole.to_owned();
        }
        let mut cuts = vec![len - 3];
        while let Some(at) = cuts
            .last()
            .and_then(|at| at.checked_sub(usize::from(self.secondary)))
        {
            if at == 0 {
                break;
            }
            cuts.push(at);
        }
        let mut out = String::with_capacity(len + cuts.len() * self.group.len());
        for (at, digit) in whole.char_indices() {
            if cuts.contains(&at) {
                out.push_str(self.group);
            }
            out.push(digit);
        }
        out
    }

    fn digits_of(&self, ascii: &str) -> String {
        if self.digits.is_empty() {
            return ascii.to_owned();
        }
        let digits: Vec<char> = self.digits.chars().collect();
        ascii
            .chars()
            .map(|c| c.to_digit(10).map_or(c, |d| digits[d as usize]))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Day = Day {
        year: 2026,
        month: 1,
        day: 5,
    };

    #[test]
    fn a_number_is_grouped_as_its_locale_groups_it() {
        assert_eq!(of("en").number(1_234_567.891, 2), "1,234,567.89");
        assert_eq!(of("de").number(1_234_567.891, 2), "1.234.567,89");
        assert_eq!(of("hi").number(12_345_678.0, 0), "1,23,45,678");
        assert_eq!(of("es").number(1234.0, 0), "1234");
        assert_eq!(of("es").number(12345.0, 0), "12.345");
        assert_eq!(of("en").number(-0.001, 2), "0.00");
        assert_eq!(of("en").number(-1500.0, 0), "-1,500");
    }

    #[test]
    fn a_percentage_sits_where_its_locale_puts_the_sign() {
        assert_eq!(of("en").percent(0.5, 0), "50%");
        assert_eq!(of("tr").percent(0.5, 0), "%50");
        assert_eq!(of("en").percent(-0.125, 1), "-12.5%");
    }

    #[test]
    fn a_date_follows_its_regions_order() {
        assert_eq!(of("en").date(&DAY, false), "1/5/26");
        assert_eq!(of("en_GB").date(&DAY, false), "05/01/2026");
        assert_eq!(of("en-GB").date(&DAY, true), "5 January 2026");
        assert_eq!(of("de").date(&DAY, true), "5. Januar 2026");
    }

    #[test]
    fn an_unknown_region_writes_as_its_language_and_an_unknown_language_as_english() {
        assert_eq!(of("de_XX").number(1000.5, 1), "1.000,5");
        assert_eq!(of("xx").number(1000.5, 1), "1,000.5");
    }
}
