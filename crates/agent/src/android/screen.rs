use std::io::Cursor;
use std::time::{Duration, Instant};

use base64::Engine as _;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, ImageFormat};
use regex::Regex;
use serde_json::{Value, json};

use crate::error::{AgentError, AgentResult};

use super::exec::{require_success, run, run_shell};
use super::{TMP_DIR, now_ms};

const SCREEN_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_INLINE_BYTES: usize = 1_700_000;

pub fn screen_info() -> AgentResult<Value> {
    let script = concat!(
        "echo __RA_SIZE__; /system/bin/wm size; ",
        "echo __RA_DENSITY__; /system/bin/wm density; ",
        "echo __RA_WINDOWS__; /system/bin/dumpsys window | /system/bin/grep -E 'mCurrentFocus|mFocusedApp|mAwake|mScreenOn|mDreamingLockscreen' ; ",
        "echo __RA_POLICY__; /system/bin/dumpsys window policy | /system/bin/grep -E 'showing=|screenState=|interactiveState=' ; ",
        "echo __RA_POWER__; /system/bin/dumpsys power | /system/bin/grep -E 'mWakefulness=' ; ",
        "echo __RA_ORIENTATION__; /system/bin/dumpsys display | /system/bin/grep -m1 mCurrentOrientation"
    );
    let output = run_shell(script, SCREEN_TIMEOUT)?;
    if !output.ok() {
        return Err(AgentError::command(format!(
            "screen query failed: {}",
            output.diagnostic()
        )));
    }
    let mut sections = std::collections::HashMap::new();
    let mut current = "";
    for line in output.stdout.lines() {
        if let Some(name) = line
            .strip_prefix("__RA_")
            .and_then(|rest| rest.strip_suffix("__"))
        {
            current = name;
            sections.insert(name.to_string(), String::new());
        } else if !current.is_empty() {
            let entry = sections.entry(current.to_string()).or_default();
            entry.push_str(line);
            entry.push('\n');
        }
    }
    let windows = sections.get("WINDOWS").map(String::as_str).unwrap_or("");
    let policy = sections.get("POLICY").map(String::as_str).unwrap_or("");
    let power = sections.get("POWER").map(String::as_str).unwrap_or("");
    let orientation = sections
        .get("ORIENTATION")
        .and_then(|text| parse_after(text, "mCurrentOrientation="))
        .and_then(|value| value.trim().parse::<u32>().ok())
        .unwrap_or(0);
    let (current_package, current_activity) = parse_focus(windows);
    let wakefulness = parse_after(power, "mWakefulness=")
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let keyguard_showing = policy.contains("showing=true");
    let screen_state = parse_after(policy, "screenState=")
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let interactive = parse_after(policy, "interactiveState=")
        .map(|value| value.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let (width, height) =
        parse_display_size(sections.get("WINDOWS").map(String::as_str).unwrap_or(""))
            .or_else(|| parse_wm_size(sections.get("SIZE").map(String::as_str).unwrap_or("")))
            .unwrap_or((0, 0));
    let physical = parse_wm_size(sections.get("SIZE").map(String::as_str).unwrap_or(""));
    let density = parse_density(sections.get("DENSITY").map(String::as_str).unwrap_or(""));
    Ok(json!({
        "width": width,
        "height": height,
        "physical_size": physical.map(|(w, h)| json!({"width": w, "height": h})),
        "density_dpi": density,
        "rotation": orientation,
        "rotation_degrees": orientation * 90,
        "screen_on": wakefulness.eq_ignore_ascii_case("awake") && screen_state == "SCREEN_STATE_ON",
        "wakefulness": wakefulness,
        "screen_state": screen_state,
        "interactive_state": interactive,
        "keyguard_showing": keyguard_showing,
        "current_package": current_package,
        "current_activity": current_activity,
        "current_focus": parse_after(windows, "mCurrentFocus=").map(|value| value.trim().to_string()),
        "focused_app": parse_after(windows, "mFocusedApp=").map(|value| value.trim().to_string()),
        "captured_at_ms": now_ms(),
    }))
}

fn parse_after<'a>(text: &'a str, marker: &str) -> Option<&'a str> {
    text.lines()
        .find_map(|line| line.split_once(marker).map(|(_, value)| value))
}

fn parse_wm_size(text: &str) -> Option<(u32, u32)> {
    let mut physical = None;
    let mut overridden = None;
    for line in text.lines() {
        let value = line.split_once(':').map(|(_, value)| value).unwrap_or(line);
        let Some((width, height)) = parse_dimensions(value) else {
            continue;
        };
        if line.contains("Override") {
            overridden = Some((width, height));
        } else if line.contains("Physical") {
            physical = Some((width, height));
        }
    }
    overridden.or(physical)
}

fn parse_display_size(text: &str) -> Option<(u32, u32)> {
    let regex = Regex::new(r"cur=(\d+)x(\d+)").ok()?;
    regex.captures(text).and_then(|captures| {
        Some((
            captures.get(1)?.as_str().parse().ok()?,
            captures.get(2)?.as_str().parse().ok()?,
        ))
    })
}

fn parse_density(text: &str) -> Option<u32> {
    let mut physical = None;
    let mut overridden = None;
    for line in text.lines() {
        let value = line.split_once(':').map(|(_, value)| value).unwrap_or(line);
        let number = value.split_whitespace().next()?.parse::<u32>().ok()?;
        if line.contains("Override") {
            overridden = Some(number);
        } else if line.contains("Physical") {
            physical = Some(number);
        }
    }
    overridden.or(physical)
}

fn parse_dimensions(text: &str) -> Option<(u32, u32)> {
    let token = text.split_whitespace().next()?;
    let (width, height) = token.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

fn parse_focus(text: &str) -> (Option<String>, Option<String>) {
    let regex = Regex::new(r"u\d+\s+([A-Za-z0-9_.]+)/([A-Za-z0-9_.$]+)").ok();
    regex
        .and_then(|regex| regex.captures(text))
        .and_then(|captures| {
            Some((
                Some(captures.get(1)?.as_str().to_string()),
                Some(captures.get(2)?.as_str().to_string()),
            ))
        })
        .unwrap_or((None, None))
}

pub struct CaptureOptions {
    pub format: String,
    pub max_width: u32,
    pub max_height: u32,
    pub quality: u8,
    pub inline: bool,
    pub save_path: Option<String>,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            format: "jpeg".to_string(),
            max_width: 720,
            max_height: 0,
            quality: 80,
            inline: true,
            save_path: None,
        }
    }
}

pub fn screen_capture(options: CaptureOptions) -> AgentResult<Value> {
    if options.max_width < 160 || options.max_width > 4000 {
        return Err(AgentError::invalid("max_width must be in range 160..=4000"));
    }
    if options.max_height != 0 && !(160..=4000).contains(&options.max_height) {
        return Err(AgentError::invalid(
            "max_height must be 0 or in range 160..=4000",
        ));
    }
    if !(30..=95).contains(&options.quality) {
        return Err(AgentError::invalid("quality must be in range 30..=95"));
    }
    let status = screen_info().ok();
    if status
        .as_ref()
        .and_then(|value| value.get("screen_on"))
        .and_then(Value::as_bool)
        == Some(false)
    {
        return Err(AgentError::command(
            "screen is off; call device_power with action=wake (the keyguard may still need to be unlocked)",
        ));
    }
    let format = match options.format.as_str() {
        "jpeg" | "jpg" => "jpeg",
        "png" => "png",
        other => {
            return Err(AgentError::invalid(format!(
                "unsupported image format {other:?}; use jpeg or png"
            )));
        }
    };

    let started = Instant::now();
    let temp = tempfile::Builder::new()
        .prefix("remote-android-shot-")
        .suffix(".png")
        .tempfile_in(TMP_DIR)
        .map_err(|error| AgentError::io("create screenshot temporary file", error))?;
    let path = temp.path().to_string_lossy().to_string();
    let capture_started = Instant::now();
    let output = run("/system/bin/screencap", &["-p", &path], SCREEN_TIMEOUT)?;
    require_success(output, "screencap")?;
    let capture_ms = capture_started
        .elapsed()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX);
    let png = std::fs::read(temp.path())
        .map_err(|error| AgentError::io("read screenshot temporary file", error))?;
    if png.len() < 8 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err(AgentError::command(
            "screencap did not produce a PNG image (the display may be secure or off)",
        ));
    }
    let source = image::load_from_memory_with_format(&png, ImageFormat::Png)
        .map_err(|error| AgentError::command(format!("decode screenshot: {error}")))?;
    let (source_width, source_height) = source.dimensions();
    if source_width == 0 || source_height == 0 {
        return Err(AgentError::command("screencap returned an empty image"));
    }
    let mut target_width = options.max_width.min(source_width);
    let mut quality = options.quality;
    let (encoded, final_width, final_height) = loop {
        let resized = resize_to(&source, target_width, options.max_height);
        let final_width = resized.width();
        let final_height = resized.height();
        let encoded = encode(&resized, format, quality)?;
        if !options.inline || encoded.len() <= MAX_INLINE_BYTES || target_width <= 240 {
            break (encoded, final_width, final_height);
        }
        target_width = (target_width * 3 / 4).max(240);
        quality = quality.saturating_sub(5).max(45);
    };
    let mime = if format == "png" {
        "image/png"
    } else {
        "image/jpeg"
    };
    let mut saved_path = None;
    if let Some(requested) = options.save_path.as_deref() {
        let target = resolve_save_path(requested, format, now_ms())?;
        std::fs::write(&target, &encoded)
            .map_err(|error| AgentError::io(format!("write {target}"), error))?;
        saved_path = Some(target);
    }
    let mut result = json!({
        "mime_type": mime,
        "format": format,
        "width": final_width,
        "height": final_height,
        "source_width": source_width,
        "source_height": source_height,
        "bytes": encoded.len(),
        "quality": if format == "jpeg" { Some(quality) } else { None },
        "saved_path": saved_path,
        "capture_ms": capture_ms,
        "elapsed_ms": started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
        "captured_at_ms": now_ms(),
        "screen_on": status.as_ref().and_then(|value| value.get("screen_on")).cloned(),
        "keyguard_showing": status.as_ref().and_then(|value| value.get("keyguard_showing")).cloned(),
        "current_package": status.as_ref().and_then(|value| value.get("current_package")).cloned(),
    });
    if options.inline {
        result["image_base64"] =
            Value::String(base64::engine::general_purpose::STANDARD.encode(&encoded));
    }
    Ok(result)
}

fn resize_to(source: &DynamicImage, max_width: u32, max_height: u32) -> DynamicImage {
    let (width, height) = source.dimensions();
    let width_scale = max_width as f64 / width as f64;
    let height_scale = if max_height == 0 {
        1.0
    } else {
        max_height as f64 / height as f64
    };
    let scale = width_scale.min(height_scale).min(1.0);
    if scale >= 0.999 {
        return source.clone();
    }
    let target_width = ((width as f64 * scale).round() as u32).max(1);
    let target_height = ((height as f64 * scale).round() as u32).max(1);
    DynamicImage::ImageRgba8(image::imageops::resize(
        source,
        target_width,
        target_height,
        FilterType::Triangle,
    ))
}

fn encode(image: &DynamicImage, format: &str, quality: u8) -> AgentResult<Vec<u8>> {
    let mut buffer = Vec::new();
    if format == "png" {
        image
            .write_to(&mut Cursor::new(&mut buffer), ImageFormat::Png)
            .map_err(|error| AgentError::command(format!("encode PNG: {error}")))?;
    } else {
        let rgb = image.to_rgb8();
        let mut encoder = JpegEncoder::new_with_quality(&mut buffer, quality);
        encoder
            .encode_image(&rgb)
            .map_err(|error| AgentError::command(format!("encode JPEG: {error}")))?;
    }
    Ok(buffer)
}

fn resolve_save_path(requested: &str, format: &str, timestamp_ms: u64) -> AgentResult<String> {
    let path = std::path::Path::new(requested);
    let is_directory = requested.ends_with('/')
        || std::fs::metadata(path)
            .map(|metadata| metadata.is_dir())
            .unwrap_or(false);
    let target = if is_directory {
        path.join(format!(
            "remote-android-{timestamp_ms}.{}",
            if format == "png" { "png" } else { "jpg" }
        ))
    } else {
        path.to_path_buf()
    };
    if let Some(parent) = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        std::fs::create_dir_all(parent)
            .map_err(|error| AgentError::io(format!("create {}", parent.display()), error))?;
    }
    Ok(target.to_string_lossy().into_owned())
}
