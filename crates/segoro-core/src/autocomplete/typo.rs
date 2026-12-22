use super::catalog::{COMMAND_CATALOG, COMMON_TYPOS};

pub(crate) fn detect_command_typo(word: &str) -> Option<(&'static str, &'static str)> {
    let w = word.to_ascii_lowercase();
    if w.len() < 2 || w.starts_with('.') || w.starts_with('/') {
        return None;
    }
    if COMMAND_CATALOG.iter().any(|&(c, _)| c == w) {
        return None;
    }
    for &(typo, fix) in COMMON_TYPOS {
        if w == typo {
            let desc = COMMAND_CATALOG
                .iter()
                .find(|&&(c, _)| c == fix)
                .map(|&(_, d)| d)
                .unwrap_or("Known command");
            return Some((fix, desc));
        }
    }
    let max_dist = if w.len() >= 5 { 2 } else { 1 };
    let mut best: Option<(&'static str, &'static str, usize)> = None;
    for &(cmd, desc) in COMMAND_CATALOG {
        if cmd.starts_with(&w) {
            return None;
        }
        let d = damerau_levenshtein(&w, cmd);
        if d <= max_dist && best.map(|b| d < b.2).unwrap_or(true) {
            best = Some((cmd, desc, d));
        }
    }
    best.map(|(c, d, _)| (c, d))
}

fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let m = a.len();
    let n = b.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut dp = vec![vec![0usize; n + 1]; m + 1];
    for (i, row) in dp.iter_mut().enumerate().take(m + 1) {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate().take(n + 1) {
        *cell = j;
    }
    for i in 1..=m {
        for j in 1..=n {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            dp[i][j] = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                dp[i][j] = dp[i][j].min(dp[i - 2][j - 2] + 1);
            }
        }
    }
    dp[m][n]
}
