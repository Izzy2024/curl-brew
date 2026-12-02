//! Download progress model and terminal output parser.
//!
//! Ported 1:1 from `Sources/CellarCore/DownloadProgress.swift`: ANSI/OSC stripping,
//! `\r`-frame splitting, and recognition of Homebrew download queues, `curl` bars and
//! meters, pnpm download/progress lines, npm fetch lines and Homebrew headings.

use std::sync::LazyLock;

/// A single progress frame parsed from package-manager output.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DownloadProgress {
    /// What is being downloaded or installed.
    pub label: String,
    /// Completion in `0.0..=1.0`, or `None` when the total size is unknown.
    pub fraction: Option<f64>,
    /// e.g. `"41.0 KB / 312.6 KB"`.
    pub transferred_text: Option<String>,
    /// e.g. `"faltan 271.6 KB"`; `None` when nothing remains.
    pub remaining_text: Option<String>,
    /// e.g. `"13%"`.
    pub percent_text: Option<String>,
    /// Ready-to-print CLI line (bar + percent + detail).
    pub cli_bar_line: String,
    /// True when the frame is the final one for its label.
    pub is_finished: bool,
}

impl DownloadProgress {
    /// Frame with just a label and no measurable progress.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            ..Self::default()
        }
    }
}

/// Spinner and cursor glyphs that make up a "noise-only" line.
const SPINNER_SCALARS: &str = "⠋⠙⠚⠞⠖⠦⠴⠲⠳⠓⠹⠸⠼⠧⠇⠏✔✘|/-\\";
/// Braille spinner prefix allowed before a Homebrew queue frame.
const QUEUE_SPINNERS: &str = "⠋⠙⠚⠞⠖⠦⠴⠲⠳⠓✔✘";
/// Homebrew phases that introduce a `==> …` heading frame.
static HOMEBREW_PHASE_PREFIXES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    vec![
        "Downloading",
        "Fetching",
        "Pouring",
        "Installing",
        "Moving",
        "Backing",
        "Linking",
        "Upgrading",
    ]
});
/// Homebrew queue phases, in the alternation order of the Swift regex.
const QUEUE_PHASES: [&str; 6] = [
    "Preparing",
    "Downloading",
    "Downloaded",
    "Verifying",
    "Verified",
    "Extracting",
];

/// Parses raw package-manager output into [`DownloadProgress`] frames.
pub struct ProgressParser;

impl ProgressParser {
    /// Removes CSI/OSC/DCS/PM/APC sequences, lone escapes and C1 controls, keeping
    /// printable text plus `\n`, `\r` and `\t`.
    pub fn strip_terminal_sequences(text: &str) -> String {
        let scalars: Vec<char> = text.chars().collect();
        let mut output = String::with_capacity(scalars.len());
        let mut index = 0;
        while index < scalars.len() {
            let scalar = scalars[index];
            if scalar == '\u{001B}' {
                index = match scalars.get(index + 1) {
                    None => index + 1,
                    Some(&'[') => skip_csi(&scalars, index + 2),
                    Some(&next @ (']' | 'P' | '^' | '_' | 'X')) => {
                        skip_string_sequence(&scalars, index + 2, next)
                    }
                    Some(_) => skip_simple_escape(&scalars, index + 1),
                };
                continue;
            }
            if scalar == '\u{009B}' {
                index = skip_csi(&scalars, index + 1);
                continue;
            }
            if scalar == '\n' || scalar == '\r' || scalar == '\t' {
                output.push(scalar);
            } else if let value = scalar as u32
                && (0x20..).contains(&value)
                && !(0x7F..=0x9F).contains(&value)
            {
                output.push(scalar);
            }
            index += 1;
        }
        output
    }

    /// Splits stripped output on `\r`/`\n`, trimming whitespace and dropping spinner-only
    /// frames, so each element is one candidate progress line.
    pub fn split_segments(text: &str) -> Vec<String> {
        Self::strip_terminal_sequences(text)
            .split(['\r', '\n'])
            .map(str::trim)
            .filter(|segment| !segment.is_empty() && !Self::is_spinner_only(segment))
            .map(ToOwned::to_owned)
            .collect()
    }

    /// Parses one raw chunk of output; the last surviving segment wins, because a `\r`
    /// frame always repaints the previous one.
    pub fn parse(raw_line: &str) -> Option<DownloadProgress> {
        let line = Self::split_segments(raw_line).into_iter().next_back()?;
        Self::parse_homebrew_queue(&line)
            .or_else(|| Self::parse_curl_progress_bar(&line))
            .or_else(|| Self::parse_curl_meter(&line))
            .or_else(|| Self::parse_pnpm_download(&line))
            .or_else(|| Self::parse_pnpm_progress(&line))
            .or_else(|| Self::parse_npm_http_fetch(&line))
            .or_else(|| Self::parse_homebrew_heading(&line))
    }

    /// True for stderr lines that carry progress or download noise instead of a real error.
    pub fn is_non_error_stderr(raw_line: &str) -> bool {
        let Some(line) = Self::split_segments(raw_line).into_iter().next_back() else {
            return true;
        };
        if Self::parse(&line).is_some() {
            return true;
        }
        // Standard curl progress table headers.
        if (line.contains("% Total") && line.contains("% Received"))
            || (line.contains("Dload") && line.contains("Upload") && line.contains("Spent"))
        {
            return true;
        }
        // curl --progress-bar warmup lines like "#=#=#" or "##O#-#".
        if Self::is_curl_warmup_bar(&line) {
            return true;
        }
        let lower = line.to_lowercase();
        if lower.starts_with("npm http ")
            || lower.starts_with("npm info ")
            || lower.starts_with("npm notice ")
            || lower.starts_with("npm timing ")
        {
            return true;
        }
        line.starts_with("==> ") || line.starts_with('✔')
    }

    /// ASCII bar for a completion fraction; unknown progress renders hollow.
    fn ascii_bar(fraction: Option<f64>, width: usize) -> String {
        let Some(fraction) = fraction else {
            return format!("[{}]", "·".repeat(width));
        };
        let clamped = fraction.clamp(0.0, 1.0);
        let filled = (clamped * width as f64).round() as usize;
        let filled = filled.min(width);
        format!("[{}{}]", "#".repeat(filled), "·".repeat(width - filled))
    }

    /// Homebrew download queue frames such as
    /// `⠲ Bottle c-ares (1.34.9) ## Downloading 41.0KB/312.6KB`.
    fn parse_homebrew_queue(line: &str) -> Option<DownloadProgress> {
        let chars: Vec<char> = line.chars().collect();
        let mut start = 0;
        // Optional spinner glyph + variation selector + whitespace.
        if let Some(&first) = chars.first()
            && QUEUE_SPINNERS.contains(first)
        {
            start = 1;
            if chars.get(start) == Some(&'\u{FE0E}') {
                start += 1;
            }
            while matches!(chars.get(start), Some(c) if c.is_whitespace()) {
                start += 1;
            }
        }
        // The Swift label group is lazy: the earliest phase occurrence whose tail matches
        // wins, and the label keeps any stray "  ##" that the cleanup step strips.
        for phase_index in start..chars.len() {
            let Some((phase, phase_len)) = phase_at(&chars, phase_index) else {
                continue;
            };
            if let Some(progress) =
                Self::finish_homebrew_match(&chars, start, phase_index, phase, phase_len)
            {
                return Some(progress);
            }
        }
        None
    }

    /// Validates the `label \s+ phase \s+ fetched / total$` tail and builds the frame.
    fn finish_homebrew_match(
        chars: &[char],
        label_start: usize,
        phase_at: usize,
        phase: &str,
        phase_len: usize,
    ) -> Option<DownloadProgress> {
        // `(.+?)\s+` needs one real label char before the separator run.
        let before = &chars[label_start..phase_at];
        if before.is_empty() || !before[before.len() - 1].is_whitespace() {
            return None;
        }
        let raw_label: String = before.iter().collect();
        let raw_label = raw_label.trim_end();
        if raw_label.is_empty() {
            return None;
        }
        let cleaned = strip_trailing_spaces_and_hashes(raw_label).trim();
        let label: &str = if cleaned.is_empty() {
            "Descargando"
        } else {
            cleaned
        };

        let mut cursor = phase_at + phase_len;
        // `\s+` before the fetched size.
        if !matches!(chars.get(cursor), Some(c) if c.is_whitespace()) {
            return None;
        }
        while matches!(chars.get(cursor), Some(c) if c.is_whitespace()) {
            cursor += 1;
        }
        let (fetched_bytes, next) = take_size(chars, cursor)?;
        cursor = next;
        while matches!(chars.get(cursor), Some(c) if c.is_whitespace()) {
            cursor += 1;
        }
        if chars.get(cursor) != Some(&'/') {
            return None;
        }
        cursor += 1;
        while matches!(chars.get(cursor), Some(c) if c.is_whitespace()) {
            cursor += 1;
        }
        // Either a dashed unknown total or a size token that reaches the end of the line.
        let total_bytes = if chars[cursor..].iter().all(|&c| c == '-') {
            if cursor == chars.len() {
                return None;
            }
            None
        } else {
            let (total, next) = take_size(chars, cursor)?;
            if next != chars.len() {
                return None;
            }
            Some(total)
        };

        let fetched_formatted = ByteSize::format(fetched_bytes);
        let phase_finished = phase == "Downloaded" || phase == "Verified";

        let Some(total_bytes) = total_bytes.filter(|&total| total > 0.0) else {
            let cli_bar = format!("{} {label} · {fetched_formatted}", Self::ascii_bar(None, 20));
            return Some(DownloadProgress {
                label: label.to_owned(),
                fraction: None,
                transferred_text: Some(fetched_formatted),
                remaining_text: None,
                percent_text: None,
                cli_bar_line: cli_bar,
                is_finished: phase_finished,
            });
        };

        let total_formatted = ByteSize::format(total_bytes);
        let fraction = if phase_finished {
            1.0
        } else {
            (fetched_bytes / total_bytes).clamp(0.0, 1.0)
        };
        let percent = (fraction * 100.0).round() as i32;
        let remaining_bytes = (total_bytes - fetched_bytes).max(0.0);
        let transferred_text = format!("{fetched_formatted} / {total_formatted}");
        let percent_text = format!("{percent}%");
        let remaining_text = if phase_finished || remaining_bytes <= 0.0 {
            None
        } else {
            Some(format!("faltan {}", ByteSize::format(remaining_bytes)))
        };
        let cli_bar = Self::build_cli_bar_line(
            fraction,
            &percent_text,
            label,
            Some(&transferred_text),
            remaining_text.as_deref(),
        );
        Some(DownloadProgress {
            label: label.to_owned(),
            fraction: Some(fraction),
            transferred_text: Some(transferred_text),
            remaining_text,
            percent_text: Some(percent_text),
            cli_bar_line: cli_bar,
            is_finished: phase_finished,
        })
    }

    /// `curl --progress-bar` lines such as `####…  72.1%`.
    fn parse_curl_progress_bar(line: &str) -> Option<DownloadProgress> {
        let chars: Vec<char> = line.chars().collect();
        if chars.last() != Some(&'%') {
            return None;
        }
        let mut number_end = chars.len() - 1;
        while matches!(number_end.checked_sub(1), Some(i) if chars[i].is_whitespace()) {
            number_end -= 1;
        }
        let mut number_start = number_end;
        while number_start > 0 && chars[number_start - 1].is_ascii_digit() {
            number_start -= 1;
        }
        if number_start == number_end {
            return None;
        }
        // Optional fractional part before the integer run: "72.1%".
        if number_start > 1
            && chars[number_start - 1] == '.'
            && chars[number_start - 2].is_ascii_digit()
        {
            number_start -= 1;
            while number_start > 0 && chars[number_start - 1].is_ascii_digit() {
                number_start -= 1;
            }
        }
        if chars[..number_start]
            .iter()
            .any(|&c| !(c.is_whitespace() || matches!(c, '#' | '=' | 'O' | '-')))
        {
            return None;
        }
        let raw: String = chars[number_start..number_end].iter().collect();
        let raw_percent: f64 = raw.parse().ok()?;
        let clamped_percent = raw_percent.clamp(0.0, 100.0);
        let fraction = clamped_percent / 100.0;
        let rounded_percent = clamped_percent.round() as i32;
        let percent_text = format!("{rounded_percent}%");
        let is_finished = clamped_percent >= 100.0;
        let remaining_percent = (100 - rounded_percent).max(0);
        let remaining_text = if is_finished {
            None
        } else {
            Some(format!("falta {remaining_percent}%"))
        };
        let label = "Descargando";
        let cli_bar = Self::build_cli_bar_line(fraction, &percent_text, label, None, remaining_text.as_deref());
        Some(DownloadProgress {
            label: label.to_owned(),
            fraction: Some(fraction),
            transferred_text: None,
            remaining_text,
            percent_text: Some(percent_text),
            cli_bar_line: cli_bar,
            is_finished,
        })
    }

    /// Standard `curl` meter table lines such as
    /// ` 45  250M   45  112M    0     0  12.5M      0  0:00:20  0:00:09  0:00:11 13.1M`.
    fn parse_curl_meter(line: &str) -> Option<DownloadProgress> {
        let parts: Vec<&str> = line.split([' ', '\t']).filter(|s| !s.is_empty()).collect();
        if parts.len() < 12 {
            return None;
        }
        let total_percent = parse_percent(parts[0])?;
        parse_percent(parts[2])?;
        parse_percent(parts[4])?;
        if !is_curl_time_token(parts[8])
            || !is_curl_time_token(parts[9])
            || !is_curl_time_token(parts[10])
        {
            return None;
        }
        let total_bytes = ByteSize::parse_curl(parts[1])?;
        let received_bytes = ByteSize::parse_curl(parts[3])?;

        if total_bytes <= 0.0 {
            return Some(DownloadProgress::new("Conectando…"));
        }
        let is_finished = total_percent >= 100 || received_bytes >= total_bytes;
        let fraction = if is_finished {
            1.0
        } else {
            (total_percent as f64 / 100.0).clamp(0.0, 1.0)
        };
        let percent_text = format!("{}%", if is_finished { 100 } else { total_percent });
        let transferred_text =
            format!("{} / {}", ByteSize::format(received_bytes), ByteSize::format(total_bytes));
        let remaining_bytes = (total_bytes - received_bytes).max(0.0);
        let remaining_text = if is_finished {
            None
        } else {
            let size_part = format!("faltan {}", ByteSize::format(remaining_bytes));
            Some(if parts[10] == "--:--:--" {
                size_part
            } else {
                format!("{size_part} · {}", parts[10])
            })
        };
        let label = "Descargando";
        let cli_bar = Self::build_cli_bar_line(
            fraction,
            &percent_text,
            label,
            Some(&transferred_text),
            remaining_text.as_deref(),
        );
        Some(DownloadProgress {
            label: label.to_owned(),
            fraction: Some(fraction),
            transferred_text: Some(transferred_text),
            remaining_text,
            percent_text: Some(percent_text),
            cli_bar_line: cli_bar,
            is_finished,
        })
    }

    /// pnpm download lines such as `Downloading typescript@5.6.2: 12.34 MB/56.78 MB`.
    fn parse_pnpm_download(line: &str) -> Option<DownloadProgress> {
        let after = line.strip_prefix("Downloading")?;
        if !after.starts_with(char::is_whitespace) {
            return None;
        }
        let after = after.trim_start();
        let chars: Vec<char> = after.chars().collect();
        // Lazy label: the first colon whose tail parses wins.
        for (colon, &c) in chars.iter().enumerate() {
            if c != ':' {
                continue;
            }
            let Some(progress) = Self::finish_pnpm_download(&chars, colon) else {
                continue;
            };
            return Some(progress);
        }
        None
    }

    /// Validates `label : \s+ fetched / total$` and builds the frame.
    fn finish_pnpm_download(chars: &[char], colon: usize) -> Option<DownloadProgress> {
        let label: String = chars[..colon].iter().collect();
        let label = label.trim().to_owned();
        if label.is_empty() {
            return None;
        }
        let mut cursor = colon + 1;
        if !matches!(chars.get(cursor), Some(c) if c.is_whitespace()) {
            return None;
        }
        while matches!(chars.get(cursor), Some(c) if c.is_whitespace()) {
            cursor += 1;
        }
        let (fetched_bytes, next) = take_size(chars, cursor)?;
        cursor = next;
        while matches!(chars.get(cursor), Some(c) if c.is_whitespace()) {
            cursor += 1;
        }
        if chars.get(cursor) != Some(&'/') {
            return None;
        }
        cursor += 1;
        while matches!(chars.get(cursor), Some(c) if c.is_whitespace()) {
            cursor += 1;
        }
        let (total_bytes, next) = take_size(chars, cursor)?;
        if next != chars.len() {
            return None;
        }
        let is_finished = fetched_bytes >= total_bytes;
        let fraction = if is_finished {
            1.0
        } else {
            (fetched_bytes / total_bytes).clamp(0.0, 1.0)
        };
        let percent = (fraction * 100.0).round() as i32;
        let percent_text = format!("{percent}%");
        let transferred_text = format!(
            "{} / {}",
            ByteSize::format(fetched_bytes),
            ByteSize::format(total_bytes)
        );
        let remaining_bytes = (total_bytes - fetched_bytes).max(0.0);
        let remaining_text = if is_finished || remaining_bytes <= 0.0 {
            None
        } else {
            Some(format!("faltan {}", ByteSize::format(remaining_bytes)))
        };
        let cli_bar = Self::build_cli_bar_line(
            fraction,
            &percent_text,
            &label,
            Some(&transferred_text),
            remaining_text.as_deref(),
        );
        Some(DownloadProgress {
            label,
            fraction: Some(fraction),
            transferred_text: Some(transferred_text),
            remaining_text,
            percent_text: Some(percent_text),
            cli_bar_line: cli_bar,
            is_finished,
        })
    }

    /// pnpm resolution lines such as
    /// `Progress: resolved 20, reused 5, downloaded 8, added 0`.
    fn parse_pnpm_progress(line: &str) -> Option<DownloadProgress> {
        let chars: Vec<char> = line.chars().collect();
        let mut cursor = 0;
        for word in ["Progress:", "resolved"] {
            cursor = expect_word(&chars, cursor, word)?;
            cursor = skip_spaces(&chars, cursor, 1)?;
        }
        let resolved = read_number(&chars, &mut cursor)?;
        let mut counts = [0i64; 3];
        for (index, word) in ["reused", "downloaded", "added"].iter().enumerate() {
            cursor = expect_char(&chars, cursor, ',')?;
            cursor = skip_spaces(&chars, cursor, 1)?;
            cursor = expect_word(&chars, cursor, word)?;
            cursor = skip_spaces(&chars, cursor, 1)?;
            counts[index] = read_number(&chars, &mut cursor)?;
        }
        // `(,\s*done)?` then end of line.
        let mut peek = cursor;
        if chars.get(peek) == Some(&',') {
            peek += 1;
            while matches!(chars.get(peek), Some(c) if c.is_whitespace()) {
                peek += 1;
            }
            if expect_word(&chars, peek, "done") == Some(peek + 3) {
                cursor = peek + 3;
            }
        }
        if cursor != chars.len() {
            return None;
        }
        let [reused, downloaded, added] = counts;
        let is_done = line.ends_with("done");
        let label = "Dependencias pnpm";

        if resolved == 0 {
            return Some(DownloadProgress {
                label: label.to_owned(),
                fraction: is_done.then_some(1.0),
                transferred_text: None,
                remaining_text: None,
                percent_text: None,
                cli_bar_line: String::new(),
                is_finished: is_done,
            });
        }
        let completed = (reused + downloaded).min(resolved);
        let fraction = if is_done {
            1.0
        } else {
            (completed as f64 / resolved as f64).clamp(0.0, 1.0)
        };
        let percent = (fraction * 100.0).round() as i32;
        let percent_text = format!("{percent}%");
        let transferred_text = format!("{completed} / {resolved} paquetes");
        let remaining_count = (resolved - completed).max(0);
        let remaining_text = if is_done || remaining_count == 0 {
            None
        } else {
            Some(format!("faltan {remaining_count}"))
        };
        let detail = format!(
            "{completed}/{resolved} paquetes ({downloaded} descargados, {reused} en caché, {added} añadidos)"
        );
        let cli_bar =
            Self::build_cli_bar_line(fraction, &percent_text, "pnpm", Some(&detail), remaining_text.as_deref());
        Some(DownloadProgress {
            label: label.to_owned(),
            fraction: Some(fraction),
            transferred_text: Some(transferred_text),
            remaining_text,
            percent_text: Some(percent_text),
            cli_bar_line: cli_bar,
            is_finished: is_done,
        })
    }

    /// npm registry fetch lines such as
    /// `npm http fetch GET 200 https://registry.npmjs.org/…/typescript-5.6.2.tgz 300ms`.
    fn parse_npm_http_fetch(line: &str) -> Option<DownloadProgress> {
        let mut cursor = 0;
        let chars: Vec<char> = line.chars().collect();
        for word in ["npm", "http", "fetch"] {
            cursor = expect_word(&chars, cursor, word)?;
            cursor = skip_spaces(&chars, cursor, 1)?;
        }
        // `\S+` method token.
        while matches!(chars.get(cursor), Some(&c) if !c.is_whitespace()) {
            cursor += 1;
        }
        cursor = skip_spaces(&chars, cursor, 1)?;
        // `\d+` status code.
        let status_start = cursor;
        while matches!(chars.get(cursor), Some(c) if c.is_ascii_digit()) {
            cursor += 1;
        }
        if cursor == status_start {
            return None;
        }
        cursor = skip_spaces(&chars, cursor, 1)?;
        // `https?://\S+`, greedy to the next whitespace or end of line.
        let token: String = chars[cursor..].iter().collect();
        let full = token.split_whitespace().next()?.to_owned();
        let scheme_stripped = full
            .strip_prefix("https://")
            .or_else(|| full.strip_prefix("http://"))?;
        if scheme_stripped.is_empty() {
            return None;
        }
        let mut name = full.rsplit('/').next().unwrap_or_default().to_owned();
        if let Some(stripped) = name.strip_suffix(".tgz") {
            name = stripped.to_owned();
        }
        if name.is_empty() || name == "-" {
            name = full
                .rsplit('/')
                .find(|part| !part.is_empty() && *part != "-")
                .unwrap_or("paquete")
                .to_owned();
        }
        Some(DownloadProgress::new(format!("Descargando {name}…")))
    }

    /// Homebrew headings such as `==> Downloading something`.
    fn parse_homebrew_heading(line: &str) -> Option<DownloadProgress> {
        let body = line.strip_prefix("==> ")?.trim();
        HOMEBREW_PHASE_PREFIXES
            .iter()
            .any(|prefix| body.starts_with(prefix))
            .then(|| DownloadProgress::new(body))
    }

    fn build_cli_bar_line(
        fraction: f64,
        percent_text: &str,
        label: &str,
        transferred_text: Option<&str>,
        remaining_text: Option<&str>,
    ) -> String {
        let mut parts = vec![
            format!("{} {percent_text}", Self::ascii_bar(Some(fraction), 20)),
            label.to_owned(),
        ];
        match (transferred_text.filter(|t| !t.is_empty()), remaining_text.filter(|r| !r.is_empty())) {
            (Some(transferred), Some(remaining)) => parts.push(format!("{transferred} ({remaining})")),
            (Some(transferred), None) => parts.push(transferred.to_owned()),
            (None, Some(remaining)) => parts.push(format!("({remaining})")),
            (None, None) => {}
        }
        parts.join(" · ")
    }

    /// True when the line is only spinner/braille glyphs and variation selectors.
    fn is_spinner_only(text: &str) -> bool {
        let mut saw_spinner = false;
        for scalar in text.chars() {
            if scalar == '\u{FE0E}' || scalar == '\u{FE0F}' || scalar == ' ' {
                continue;
            }
            if SPINNER_SCALARS.contains(scalar) || ('\u{2800}'..='\u{28FF}').contains(&scalar) {
                saw_spinner = true;
            } else {
                return false;
            }
        }
        saw_spinner
    }

    /// True for `curl --progress-bar` warmup lines built from `#`, `=`, `O`, `-` and spaces.
    fn is_curl_warmup_bar(text: &str) -> bool {
        let mut saw_glyph = false;
        for scalar in text.chars() {
            match scalar {
                '#' | '=' | 'O' | '-' => saw_glyph = true,
                ' ' => continue,
                _ => return false,
            }
        }
        saw_glyph
    }
}

/// Skips a CSI sequence body that begins at `start`, returning the next output index.
fn skip_csi(scalars: &[char], start: usize) -> usize {
    let mut end = start;
    while end < scalars.len() && !(0x40..=0x7E).contains(&(scalars[end] as u32)) {
        end += 1;
    }
    if end < scalars.len() {
        end + 1
    } else {
        scalars.len()
    }
}

/// Skips an OSC/DCS/PM/APC/SOS string terminated by BEL, ST or 0x9C.
fn skip_string_sequence(scalars: &[char], start: usize, _kind: char) -> usize {
    let mut end = start;
    while end < scalars.len() {
        if scalars[end] == '\u{0007}' || scalars[end] == '\u{009C}' {
            return end + 1;
        }
        if scalars[end] == '\u{001B}'
            && let Some(&'\\') = scalars.get(end + 1)
        {
            return end + 2;
        }
        end += 1;
    }
    end
}

/// Skips `ESC [intermediates]* final`, returning the next output index.
fn skip_simple_escape(scalars: &[char], start: usize) -> usize {
    let mut end = start;
    while end < scalars.len() && (0x20..=0x2F).contains(&(scalars[end] as u32)) {
        end += 1;
    }
    if end < scalars.len() && (0x30..=0x7E).contains(&(scalars[end] as u32)) {
        end + 1
    } else {
        end
    }
}

/// Removes a trailing `\s+#+` run, mirroring the Swift label cleanup regex.
fn strip_trailing_spaces_and_hashes(label: &str) -> &str {
    let trimmed = label.trim_end();
    if !trimmed.ends_with('#') {
        return trimmed;
    }
    let hash_start = trimmed.trim_end_matches('#').len();
    let before = trimmed[..hash_start].trim_end();
    if before.len() == hash_start {
        // No whitespace between label and hashes: the regex does not apply.
        trimmed
    } else {
        before
    }
}

/// Returns the queue phase starting at `index`, if any.
fn phase_at(chars: &[char], index: usize) -> Option<(&'static str, usize)> {
    QUEUE_PHASES.iter().find_map(|&phase| {
        let mut i = index;
        for expected in phase.chars() {
            if chars.get(i) != Some(&expected) {
                return None;
            }
            i += 1;
        }
        Some((phase, i - index))
    })
}

/// Reads a `123`, `1.5`, `12.34 MB` style size token at `start`, returning its byte value
/// and the index just past the unit. Validation is delegated to [`ByteSize::parse`].
fn take_size(chars: &[char], start: usize) -> Option<(f64, usize)> {
    let mut cursor = start;
    let digits_start = cursor;
    while matches!(chars.get(cursor), Some(c) if c.is_ascii_digit()) {
        cursor += 1;
    }
    if cursor == digits_start {
        return None;
    }
    if chars.get(cursor) == Some(&'.') {
        let decimal_start = cursor + 1;
        cursor += 1;
        while matches!(chars.get(cursor), Some(c) if c.is_ascii_digit()) {
            cursor += 1;
        }
        if cursor == decimal_start {
            return None;
        }
    }
    while matches!(chars.get(cursor), Some(c) if c.is_whitespace()) {
        cursor += 1;
    }
    while matches!(chars.get(cursor), Some(c) if c.is_ascii_alphabetic()) {
        cursor += 1;
    }
    let token: String = chars[start..cursor].iter().collect();
    let value = ByteSize::parse(&token)?;
    Some((value, cursor))
}

/// Expects `word` at `cursor` after exactly the given position, no separator handling.
fn expect_word(chars: &[char], cursor: usize, word: &str) -> Option<usize> {
    let mut i = cursor;
    for expected in word.chars() {
        if chars.get(i) != Some(&expected) {
            return None;
        }
        i += 1;
    }
    Some(i)
}

/// Expects a specific character at `cursor`.
fn expect_char(chars: &[char], cursor: usize, expected: char) -> Option<usize> {
    (chars.get(cursor) == Some(&expected)).then_some(cursor + 1)
}

/// Skips at least `minimum` whitespace characters.
fn skip_spaces(chars: &[char], cursor: usize, minimum: usize) -> Option<usize> {
    let mut end = cursor;
    while matches!(chars.get(end), Some(c) if c.is_whitespace()) {
        end += 1;
    }
    (end >= cursor + minimum).then_some(end)
}

/// Reads an unsigned number and leaves the cursor right after it.
fn read_number(chars: &[char], cursor: &mut usize) -> Option<i64> {
    let start = *cursor;
    while matches!(chars.get(*cursor), Some(c) if c.is_ascii_digit()) {
        *cursor += 1;
    }
    if *cursor == start {
        return None;
    }
    chars[start..*cursor].iter().collect::<String>().parse().ok()
}

/// Parses a 0–100 percent column of the curl meter table.
fn parse_percent(token: &str) -> Option<i64> {
    let value: i64 = token.parse().ok()?;
    (0..=100).contains(&value).then_some(value)
}

/// `--:--:--` or `H:MM:SS`.
fn is_curl_time_token(token: &str) -> bool {
    if token == "--:--:--" {
        return true;
    }
    let mut parts = token.split(':');
    let Some(hours) = parts.next() else {
        return false;
    };
    let minutes = parts.next();
    let seconds = parts.next();
    if parts.next().is_some() || hours.is_empty() || !hours.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    matches!(minutes, Some(m) if m.len() == 2 && m.bytes().all(|b| b.is_ascii_digit()))
        && matches!(seconds, Some(s) if s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit()))
}

/// Byte sizes in the formats Homebrew, curl and pnpm print.
mod byte_size {
    /// Parses `41.0KB`, `12.34 MB`, `1B`… (`[KMGT]i?B` units; decimal K/M/G/T).
    pub fn parse(text: &str) -> Option<f64> {
        let trimmed = text.trim();
        let chars: Vec<char> = trimmed.chars().collect();
        let mut i = 0;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        if i == 0 {
            return None;
        }
        let mut number_end = i;
        if chars.get(i) == Some(&'.') {
            let mut j = i + 1;
            while matches!(chars.get(j), Some(c) if c.is_ascii_digit()) {
                j += 1;
            }
            if j == i + 1 {
                return None;
            }
            number_end = j;
        }
        let number: String = chars[..number_end].iter().collect();
        let value: f64 = number.parse().ok()?;
        let mut k = number_end;
        while matches!(chars.get(k), Some(c) if c.is_whitespace()) {
            k += 1;
        }
        let unit: String = chars[k..].iter().collect();
        let multiplier = match unit.as_str() {
            "B" => 1.0,
            "KB" => 1_000.0,
            "MB" => 1_000_000.0,
            "GB" => 1_000_000_000.0,
            "TB" => 1_000_000_000_000.0,
            "KiB" => 1_024.0,
            "MiB" => 1_048_576.0,
            "GiB" => 1_073_741_824.0,
            "TiB" => 1_099_511_627_776.0,
            _ => return None,
        };
        Some(value * multiplier)
    }

    /// Parses curl meter columns: bare numbers or `250M` style suffixes (powers of 1024).
    pub fn parse_curl(text: &str) -> Option<f64> {
        let trimmed = text.trim();
        if let Ok(value) = trimmed.parse::<f64>() {
            return Some(value);
        }
        let mut chars = trimmed.chars();
        let last = chars.next_back()?;
        let head: String = chars.collect();
        let value: f64 = head.parse().ok()?;
        match last {
            'k' | 'K' => Some(value * 1_024.0),
            'm' | 'M' => Some(value * 1_048_576.0),
            'g' | 'G' => Some(value * 1_073_741_824.0),
            't' | 'T' => Some(value * 1_099_511_627_776.0),
            _ => None,
        }
    }

    /// Human-readable size: `980 B`, `41.0 KB`, `1.2 MB`, `1.05 GB`.
    pub fn format(bytes: f64) -> String {
        let value = bytes.max(0.0);
        if value < 1_000.0 {
            return format!("{} B", value.round() as i64);
        }
        if value < 1_000_000.0 {
            return format!("{:.1} KB", value / 1_000.0);
        }
        if value < 1_000_000_000.0 {
            return format!("{:.1} MB", value / 1_000_000.0);
        }
        format!("{:.2} GB", value / 1_000_000_000.0)
    }
}

use byte_size as ByteSize;
