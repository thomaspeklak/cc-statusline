mod colors;

use colors::{
    BG_INPUT, BG_MODEL, BG_OUTPUT, BG_PATH, BG_TIME, BG_USAGE, BOLD, FG_TEXT, RESET, SEP,
};
use serde::Deserialize;
use std::fmt::Write;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Component, Path};
use std::time::{SystemTime, UNIX_EPOCH};

const CONTEXT_WINDOW: u64 = 200_000;
const SESSION_DURATION_SECS: u64 = 5 * 60 * 60;

#[derive(Debug, Deserialize)]
struct StatusInput {
    #[serde(default)]
    transcript_path: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    model: Option<ModelInfo>,
    #[serde(default)]
    workspace: Option<Workspace>,
}

#[derive(Debug, Deserialize)]
struct ModelInfo {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Workspace {
    #[serde(default)]
    current_dir: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TranscriptLine {
    #[serde(default)]
    timestamp: Option<String>,
    #[serde(default)]
    message: Option<Message>,
    #[serde(default)]
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct Message {
    #[serde(default)]
    usage: Option<Usage>,
}

#[derive(Debug, Deserialize)]
struct Usage {
    #[serde(default)]
    input_tokens: Option<u64>,
    #[serde(default)]
    output_tokens: Option<u64>,
    #[serde(default)]
    cache_read_input_tokens: Option<u64>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u64>,
}

#[derive(Debug, Default)]
struct TranscriptMetrics {
    input_tokens: u64,
    output_tokens: u64,
    context_length: u64,
    rate_limit_end: Option<SystemTime>,
}

fn main() {
    let input: StatusInput = match read_stdin() {
        Ok(data) => match serde_json::from_str(&data) {
            Ok(input) => input,
            Err(_) => return,
        },
        Err(_) => return,
    };

    let metrics = input
        .transcript_path
        .as_deref()
        .map(parse_transcript)
        .unwrap_or_default();

    let model = if let Some(ref model_info) = input.model {
        model_info
            .display_name
            .as_deref()
            .or(model_info.id.as_deref())
            .map(shorten_model_name)
            .unwrap_or_else(|| "Unknown".to_string())
    } else {
        "Unknown".to_string()
    };

    let path = input
        .workspace
        .as_ref()
        .and_then(|w| w.current_dir.as_deref())
        .or(input.cwd.as_deref())
        .map(shorten_path)
        .unwrap_or_else(|| "~".to_string());

    let window_pct = format!(
        "{}%",
        ((metrics.context_length as f64 / CONTEXT_WINDOW as f64) * 100.0).round() as u64
    );
    let input_tokens = format_tokens(metrics.input_tokens);
    let output_tokens = format_tokens(metrics.output_tokens);
    let time_left = metrics
        .rate_limit_end
        .map(format_time_remaining)
        .unwrap_or_else(|| "N/A".to_string());

    print_powerline_status(
        &model,
        &path,
        &window_pct,
        &input_tokens,
        &output_tokens,
        &time_left,
    );
}

fn read_stdin() -> io::Result<String> {
    let mut buffer = String::new();
    io::stdin().read_to_string(&mut buffer)?;
    Ok(buffer)
}

/// Single-pass transcript parser: collects token totals, context length, and rate limit window.
fn parse_transcript(transcript_path: &str) -> TranscriptMetrics {
    let mut metrics = TranscriptMetrics::default();

    let file = match File::open(transcript_path) {
        Ok(f) => f,
        Err(_) => return metrics,
    };

    let reader = BufReader::new(file);
    let mut most_recent_ts: Option<SystemTime> = None;
    // For rate limit: track sorted timestamps of main-chain API calls
    let mut prev_ts: Option<SystemTime> = None;
    let mut most_recent_api_ts: Option<SystemTime> = None;
    let mut continuous_start: Option<SystemTime> = None;

    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => continue,
        };

        if line.trim().is_empty() {
            continue;
        }

        let entry: TranscriptLine = match serde_json::from_str(&line) {
            Ok(t) => t,
            Err(_) => continue,
        };

        let is_sidechain = entry.is_sidechain == Some(true);

        let usage = match entry.message.as_ref().and_then(|m| m.usage.as_ref()) {
            Some(u) => u,
            None => continue,
        };

        metrics.input_tokens += usage.input_tokens.unwrap_or(0);
        metrics.output_tokens += usage.output_tokens.unwrap_or(0);

        if is_sidechain {
            continue;
        }

        // Main-chain entry: track context length and rate limit timestamps
        let ts = match entry
            .timestamp
            .as_deref()
            .and_then(|s| parse_timestamp(s).ok())
        {
            Some(t) => t,
            None => continue,
        };

        // Context length = input tokens of most recent main-chain entry
        if most_recent_ts.is_none() || ts > most_recent_ts.unwrap() {
            most_recent_ts = Some(ts);
            metrics.context_length = usage.input_tokens.unwrap_or(0)
                + usage.cache_read_input_tokens.unwrap_or(0)
                + usage.cache_creation_input_tokens.unwrap_or(0);
        }

        // Rate limit window: only entries with both input and output tokens
        if usage.input_tokens.is_none() || usage.output_tokens.is_none() {
            continue;
        }

        most_recent_api_ts = Some(ts);

        // Track continuous work start: reset when gap >= session duration
        match (prev_ts, continuous_start) {
            (Some(prev), _) => {
                if let Ok(gap) = ts.duration_since(prev) {
                    if gap.as_secs() >= SESSION_DURATION_SECS {
                        continuous_start = Some(ts);
                    }
                }
            }
            (None, _) => {
                continuous_start = Some(ts);
            }
        }
        prev_ts = Some(ts);
    }

    // Compute rate limit end time
    if let (Some(most_recent), Some(start)) = (most_recent_api_ts, continuous_start) {
        let now = SystemTime::now();
        let within_session = now
            .duration_since(most_recent)
            .map(|d| d.as_secs() <= SESSION_DURATION_SECS)
            .unwrap_or(false);

        if within_session {
            let floored = floor_to_hour(start);
            let end = floored + std::time::Duration::from_secs(SESSION_DURATION_SECS);
            metrics.rate_limit_end = Some(end);
        }
    }

    metrics
}

fn parse_timestamp(ts: &str) -> Result<SystemTime, ()> {
    let ts = ts.trim_end_matches('Z');

    let parts: Vec<&str> = ts.split('T').collect();
    if parts.len() != 2 {
        return Err(());
    }

    let date_parts: Vec<&str> = parts[0].split('-').collect();
    if date_parts.len() != 3 {
        return Err(());
    }

    let year: i32 = date_parts[0].parse().map_err(|_| ())?;
    let month: u32 = date_parts[1].parse().map_err(|_| ())?;
    let day: u32 = date_parts[2].parse().map_err(|_| ())?;

    let time_parts: Vec<&str> = parts[1].split(':').collect();
    if time_parts.len() < 2 {
        return Err(());
    }

    let hour: u32 = time_parts[0].parse().map_err(|_| ())?;
    let minute: u32 = time_parts[1].parse().map_err(|_| ())?;
    let second: u32 = if time_parts.len() > 2 {
        time_parts[2]
            .split('.')
            .next()
            .unwrap_or("0")
            .parse()
            .map_err(|_| ())?
    } else {
        0
    };

    let days = days_since_unix_epoch(year, month, day);
    let secs =
        (days as u64) * 86400 + (hour as u64) * 3600 + (minute as u64) * 60 + (second as u64);

    Ok(UNIX_EPOCH + std::time::Duration::from_secs(secs))
}

fn days_since_unix_epoch(year: i32, month: u32, day: u32) -> i32 {
    let mut days = 0;
    for y in 1970..year {
        days += if is_leap_year(y) { 366 } else { 365 };
    }
    let days_in_month = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for m in 1..month {
        days += days_in_month[(m - 1) as usize];
        if m == 2 && is_leap_year(year) {
            days += 1;
        }
    }
    days + day as i32 - 1
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn floor_to_hour(time: SystemTime) -> SystemTime {
    let secs = time.duration_since(UNIX_EPOCH).unwrap().as_secs();
    UNIX_EPOCH + std::time::Duration::from_secs((secs / 3600) * 3600)
}

fn shorten_model_name(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.contains("opus") {
        "Opus".to_string()
    } else if lower.contains("sonnet") {
        "Sonnet".to_string()
    } else if lower.contains("haiku") {
        "Haiku".to_string()
    } else {
        name.split('-')
            .next()
            .unwrap_or(name)
            .chars()
            .take(10)
            .collect()
    }
}

fn shorten_path(path: &str) -> String {
    let working_path = match std::env::var("HOME") {
        Ok(home) if path.starts_with(&home) => path.replacen(&home, "~", 1),
        _ => path.to_string(),
    };

    let components: Vec<_> = Path::new(&working_path)
        .components()
        .filter_map(|c| match c {
            Component::Normal(os_str) => Some(os_str.to_string_lossy().to_string()),
            Component::RootDir => Some("/".to_string()),
            Component::CurDir => Some(".".to_string()),
            Component::ParentDir => Some("..".to_string()),
            Component::Prefix(_) => None,
        })
        .collect();

    if components.len() <= 2 {
        return working_path;
    }

    let split = components.len() - 2;
    let abbreviated: Vec<String> = components
        .iter()
        .enumerate()
        .map(|(i, comp)| {
            if i < split {
                comp.chars()
                    .next()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| comp.clone())
            } else {
                comp.clone()
            }
        })
        .collect();

    abbreviated.join("/")
}

fn format_tokens(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

fn format_time_remaining(end_time: SystemTime) -> String {
    match end_time.duration_since(SystemTime::now()) {
        Ok(duration) => {
            let secs = duration.as_secs();
            let hours = secs / 3600;
            let minutes = (secs % 3600) / 60;
            if hours > 0 {
                format!("{}h{}m", hours, minutes)
            } else if minutes > 0 {
                format!("{}m", minutes)
            } else {
                "< 1m".to_string()
            }
        }
        Err(_) => "Expired".to_string(),
    }
}

fn print_powerline_status(
    model: &str,
    path: &str,
    window_pct: &str,
    input_tokens: &str,
    output_tokens: &str,
    time_left: &str,
) {
    let input_str = format!("↓{}", input_tokens);
    let output_str = format!("↑{}", output_tokens);
    let time_str = format!("⏱{}", time_left);

    let segments: [(&str, (u8, u8, u8)); 6] = [
        (model, BG_MODEL),
        (path, BG_PATH),
        (window_pct, BG_USAGE),
        (input_str.as_str(), BG_INPUT),
        (output_str.as_str(), BG_OUTPUT),
        (time_str.as_str(), BG_TIME),
    ];

    let mut output = String::with_capacity(512);
    let (tr, tg, tb) = FG_TEXT;

    for (i, (text, (r, g, b))) in segments.iter().enumerate() {
        // Segment content
        let _ = write!(
            output,
            "\x1b[48;2;{r};{g};{b}m\x1b[38;2;{tr};{tg};{tb}m{BOLD} {text} {RESET}"
        );

        // Powerline separator: current bg as fg, next bg (or default) behind it
        if i < segments.len() - 1 {
            let (nr, ng, nb) = segments[i + 1].1;
            let _ = write!(
                output,
                "\x1b[48;2;{nr};{ng};{nb}m\x1b[38;2;{r};{g};{b}m{SEP}{RESET}"
            );
        } else {
            let _ = write!(output, "\x1b[38;2;{r};{g};{b}m{SEP}{RESET}");
        }
    }

    println!("{output}");
}
