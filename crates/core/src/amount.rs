/// How an amount is rounded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Round {
    /// For what is counted.
    Nearest,
    /// For a promise.
    Down,
    /// For a limit.
    Up,
}

/// A number with a comma for each thousand, such as "1,234,567".
#[must_use]
pub fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

/// An amount of bytes, such as "4.9 GB". In powers of 1000, as disks are sold and as macOS shows them. Stops at
/// GB, so the rows visibly add up to the size of the disk.
#[must_use]
pub fn amount(bytes: u64, round: Round) -> String {
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let tenths = |step: u64| match round {
        Round::Nearest => (bytes + step / 2) / step,
        Round::Down => bytes / step,
        Round::Up => bytes.div_ceil(step),
    };
    let (tenths, unit) = [(tenths(100), "kB"), (tenths(100_000), "MB")]
        .into_iter()
        .find(|(tenths, _)| *tenths < 10_000)
        .unwrap_or((tenths(100_000_000), "GB"));
    format!("{}.{} {unit}", tenths / 10, tenths % 10)
}
