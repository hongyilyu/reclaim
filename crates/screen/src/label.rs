//! Text that fits into a bubble.

use unicode_segmentation::UnicodeSegmentation as _;

/// A name on one or more lines, with a size and a third line if there is room for them.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Label {
    /// The size of the letters in the name, in pixels.
    pub font_size: f32,
    /// The height of a line of the name, for letters of size 1.
    line_height: f32,
    pub name: Vec<String>,
    /// Smaller lines below the name.
    pub below: Vec<String>,
}

/// How wide a text is, for letters with a size of 1.
pub(crate) trait Measure {
    fn bold(&self, text: &str) -> f32;
    fn regular(&self, text: &str) -> f32;
}

/// Lines below the name, compared to the letters of the name.
const BELOW: f32 = 0.84;
const SMALLEST: f32 = 11.;

impl Label {
    /// Fits a label into a circle with this radius in pixels. `None` if nothing readable fits.
    ///
    /// It leaves the third line out first and then the size, and only then makes the letters smaller.
    pub(crate) fn fit(radius: f32, name: &str, size: &str, third: Option<&str>, measure: &dyn Measure) -> Option<Self> {
        if radius < 19. {
            return None;
        }
        let biggest = (radius * 0.235).clamp(11.5, 30.);
        let lines = match radius {
            58.0.. => 3,
            23.0.. => 2,
            _ => 1,
        };
        let name = Name::new(name, measure);
        let line_height = name.line_height;
        let third = third.filter(|_| radius >= 62.);
        let mut choices = vec![(vec![size], 0.72), (vec![], 0.5)];
        if let Some(third) = third {
            choices.insert(0, (vec![size, third], 0.72));
        }
        choices.into_iter().find_map(|(below, least)| {
            let below: Vec<_> = below.into_iter().map(|line| (line, measure.regular(line))).collect();
            let least = (biggest * least).max(SMALLEST);
            let mut font_size = (biggest * 2.).round() / 2.;
            while font_size >= least {
                if let Some(name) = name.fit(radius, font_size, lines, &below, measure) {
                    let below = below.iter().map(|(line, _)| (*line).to_owned()).collect();
                    return Some(Self { font_size, line_height, name, below });
                }
                font_size -= 0.5;
            }
            None
        })
    }

    /// The height of a line of the name.
    pub(crate) fn line(&self) -> f32 {
        self.font_size * self.line_height
    }

    /// The size of the letters below the name.
    pub(crate) fn below_size(&self) -> f32 {
        below_size(self.font_size)
    }

    /// The height of a line below the name.
    pub(crate) fn below_line(&self) -> f32 {
        self.below_size() * 1.12
    }

    pub(crate) fn height(&self) -> f32 {
        self.name.len() as f32 * self.line() + self.below.len() as f32 * self.below_line()
    }
}

fn below_size(font_size: f32) -> f32 {
    (font_size * BELOW).round().max(SMALLEST)
}

/// A name, cut where a line may break.
struct Name<'a> {
    name: &'a str,
    /// Each word with what follows it, how wide it is, and how wide it is without the space at its end.
    words: Vec<(&'a str, f32, f32)>,
    /// The height of a line, for letters of size 1.
    line_height: f32,
}

impl<'a> Name<'a> {
    fn new(name: &'a str, measure: &dyn Measure) -> Self {
        let words = split(name).map(|word| (word, measure.bold(word), measure.bold(word.trim_end())));
        Self { name, words: words.collect(), line_height: line_height(name) }
    }

    /// Breaks the name into lines that fit into the circle together with the lines below it.
    fn fit(
        &self,
        radius: f32,
        font_size: f32,
        most_lines: usize,
        below: &[(&str, f32)],
        measure: &dyn Measure,
    ) -> Option<Vec<String>> {
        let most = radius * if radius < 34. { 1.75 } else { 1.6 };
        let name = self.wrap(most / font_size, most_lines, measure);
        let shown: usize = name.iter().map(|line| line.trim_end_matches('…').graphemes(true).count()).sum();
        if shown < self.name.graphemes(true).count().min(6) {
            return None;
        }
        let (line, below_size) = (font_size * self.line_height, below_size(font_size));
        let rows = name.iter().map(|row| (measure.bold(row) * font_size, line));
        let rows = rows.chain(below.iter().map(|(_, width)| (width * below_size, below_size * 1.12)));
        let rows: Vec<_> = rows.collect();
        let mut top = -rows.iter().map(|(_, height)| height).sum::<f32>() / 2.;
        let fits = rows.into_iter().all(|(width, height)| {
            let farthest = (top + height * 0.15).abs().max((top + height * 0.85).abs());
            top += height;
            farthest < radius && width <= 2. * (radius * radius - farthest * farthest).sqrt() - radius * 0.05
        });
        fits.then_some(name)
    }

    /// Breaks the name into lines of this width, for letters with a size of 1. What doesn't fit is cut off.
    fn wrap(&self, most: f32, most_lines: usize, measure: &dyn Measure) -> Vec<String> {
        let mut lines: Vec<(String, f32)> = Vec::new();
        for &(word, width, trimmed) in &self.words {
            let last_line = lines.len() == most_lines;
            match lines.last_mut() {
                Some((line, used)) if *used + trimmed <= most || last_line => {
                    line.push_str(word);
                    *used += width;
                    if last_line && *used > most {
                        break;
                    }
                }
                _ => lines.push((word.to_owned(), width)),
            }
        }
        lines.into_iter().map(|(line, _)| cut(line.trim_end(), most, measure)).collect()
    }
}

/// Shortens a text to this width, with a sign that something is missing.
fn cut(text: &str, most: f32, measure: &dyn Measure) -> String {
    if measure.bold(text) <= most {
        return text.to_owned();
    }
    let mut ends: Vec<usize> = text.grapheme_indices(true).map(|(at, _)| at).skip(1).collect();
    let shortened = |end: usize| format!("{}…", text[..end].trim_end());
    // The longest beginning that fits. Its width grows with its length, so half of what is left can go each time.
    let fits = ends.partition_point(|&end| measure.bold(&shortened(end)) <= most);
    ends.truncate(fits.max(1));
    ends.last().map_or_else(|| text.to_owned(), |&end| shortened(end))
}

/// Cuts a text after spaces and after signs that join words. Scripts that don't use spaces can break anywhere.
fn split(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let mut may_break = false;
        let end = rest.grapheme_indices(true).find_map(|(at, grapheme)| {
            let joins = grapheme.chars().all(|c| c.is_whitespace() || matches!(c, '-' | '_' | '.' | '/'));
            let alone = breaks_anywhere(grapheme);
            let breaks = !joins && (may_break || (at > 0 && alone));
            may_break = joins || alone;
            breaks.then_some(at)
        });
        let end = end.unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        rest = after;
        (!word.is_empty()).then_some(word)
    })
}

/// The height of a line of a name, for letters of size 1. The letters of Sofia Sans and those of Chinese, Japanese and
/// Korean fit closely. Other scripts, such as Arabic, reach higher and lower.
fn line_height(name: &str) -> f32 {
    let is_low =
        |c: char| c < '\u{530}' || ('\u{2000}'..'\u{2100}').contains(&c) || breaks_anywhere(c.encode_utf8(&mut [0; 4]));
    if name.chars().all(is_low) { 1.02 } else { 1.3 }
}

/// Chinese, Japanese and Korean.
fn breaks_anywhere(grapheme: &str) -> bool {
    let is_one = |c| {
        matches!(
            c,
            '\u{2e80}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}'
        )
    };
    grapheme.chars().next().is_some_and(is_one)
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "a failed step must stop the test")]
mod tests {
    use super::*;

    /// Every letter is half as wide as it is high.
    struct Even;

    impl Measure for Even {
        fn bold(&self, text: &str) -> f32 {
            text.graphemes(true).count() as f32 * 0.5
        }

        fn regular(&self, text: &str) -> f32 {
            self.bold(text)
        }
    }

    fn fit(radius: f32, name: &str, third: Option<&str>) -> Option<Label> {
        let label = Label::fit(radius, name, "41.2 GB", third, &Even)?;
        let mut top = -label.height() / 2.;
        let rows = label.name.iter().map(|row| (row, label.font_size, label.line()));
        for (row, size, height) in
            rows.chain(label.below.iter().map(|row| (row, label.below_size(), label.below_line())))
        {
            let middle = top + height / 2.;
            assert!(middle.hypot(Even.bold(row) * size / 2.) <= radius, "{row} sticks out of {radius}");
            top += height;
        }
        Some(label)
    }

    #[test]
    fn lines_of_high_scripts_are_farther_apart() {
        let line = |name| fit(100., name, None).unwrap().line() / fit(100., name, None).unwrap().font_size;
        assert!(line("atlas mobile") < 1.1 && line("项目文件夹") < 1.1);
        assert!(line("مشروع إدارة الملفات") > 1.2);
    }

    #[test]
    fn a_big_bubble_says_everything() {
        let label = fit(100., "atlas", Some("3.6 GB suggested")).unwrap();
        assert_eq!(
            (label.name, label.below),
            (vec!["atlas".to_owned()], vec!["41.2 GB".into(), "3.6 GB suggested".into()])
        );
    }

    #[test]
    fn a_small_bubble_leaves_out_what_matters_less() {
        assert_eq!(fit(50., "atlas", Some("3.6 GB suggested")).unwrap().below, ["41.2 GB"]);
        assert_eq!(fit(20., "atlas", None).unwrap().below, [""; 0]);
        assert_eq!(fit(10., "atlas", None), None);
    }

    #[test]
    fn long_names_break_between_words_and_end_with_a_sign() {
        let label = fit(80., "platform-services-monorepo-with-legacy-billing", None).unwrap();
        assert!(label.name.len() > 1 && label.name[0].ends_with('-'), "{:?}", label.name);
        assert!(label.name.last().unwrap().ends_with('…'), "{:?}", label.name);
    }

    #[test]
    fn scripts_without_spaces_break_too() {
        let label = fit(60., "項目文件夾備份二零二六年十二月", None).unwrap();
        assert!(label.name.len() > 1, "{:?}", label.name);
    }

    #[test]
    fn nothing_is_cut_in_the_middle_of_a_character() {
        for radius in 19..120 {
            for name in [
                "👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦👩‍👩‍👧‍👦",
                "e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}e\u{301}",
                "",
                " ",
                "-",
            ] {
                let Some(label) = fit(radius as f32, name, None) else { continue };
                let shown: String = label.name.concat();
                let whole: Vec<_> = name.graphemes(true).collect();
                assert!(shown.trim_end_matches('…').graphemes(true).all(|shown| whole.contains(&shown)), "{shown}");
            }
        }
    }
}
