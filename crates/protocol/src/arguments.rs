//! Shared argument decoding and validation for basic file and process tools.
//! Filesystem type/permission checks still belong to the Agent implementation.

use serde::Deserialize;

pub const READ_TEXT_MAX_BYTES: usize = 1024 * 1024;
pub const READ_FILE_LINES_MAX_BYTES: usize = 1024 * 1024;
pub const READ_FILE_LINES_MAX_LINES: u64 = 10_000;
pub const READ_FILE_LINES_DEFAULT_LINES: u64 = 200;
pub const TAIL_TEXT_MAX_BYTES: usize = 1024 * 1024;
pub const FILE_HASH_MAX_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_TAIL_LINES: usize = 10_000;
pub const MAX_PID_RESULTS: usize = 1024;

pub trait ValidateArguments {
    fn validate(&self) -> Result<(), String>;
}

pub fn validate_path(path: &str) -> Result<(), String> {
    if path.is_empty() || path.contains('\0') {
        Err("path must be non-empty without NUL".into())
    } else {
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadTextArgs {
    pub path: String,
    #[serde(default)]
    pub offset: u64,
    #[serde(default = "default_read_bytes")]
    pub max_bytes: usize,
}

impl ValidateArguments for ReadTextArgs {
    fn validate(&self) -> Result<(), String> {
        validate_path(&self.path)?;
        if self.max_bytes > READ_TEXT_MAX_BYTES {
            return Err(format!(
                "max_bytes must be in range 0..={READ_TEXT_MAX_BYTES}"
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadFileLinesArgs {
    pub path: String,
    #[serde(default = "default_start_line")]
    pub start_line: u64,
    pub end_line: Option<u64>,
    #[serde(default = "default_line_bytes")]
    pub max_bytes: usize,
}

impl ValidateArguments for ReadFileLinesArgs {
    fn validate(&self) -> Result<(), String> {
        validate_path(&self.path)?;
        if self.start_line == 0 {
            return Err("start_line must be at least 1".into());
        }
        if let Some(end_line) = self.end_line {
            if end_line < self.start_line {
                return Err("end_line must be greater than or equal to start_line".into());
            }
            if end_line - self.start_line >= READ_FILE_LINES_MAX_LINES {
                return Err(format!(
                    "line range must not exceed {READ_FILE_LINES_MAX_LINES} lines"
                ));
            }
        }
        if self.max_bytes > READ_FILE_LINES_MAX_BYTES {
            return Err(format!(
                "max_bytes must be in range 0..={READ_FILE_LINES_MAX_BYTES}"
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TailTextArgs {
    pub path: String,
    #[serde(default = "default_tail_lines")]
    pub lines: usize,
    #[serde(default = "default_tail_bytes")]
    pub max_bytes: usize,
}

impl ValidateArguments for TailTextArgs {
    fn validate(&self) -> Result<(), String> {
        validate_path(&self.path)?;
        if self.lines > MAX_TAIL_LINES || self.max_bytes > TAIL_TEXT_MAX_BYTES {
            return Err(format!(
                "lines must be in range 0..={MAX_TAIL_LINES} and max_bytes in 0..={TAIL_TEXT_MAX_BYTES}"
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteTextArgs {
    pub path: String,
    pub content: String,
}

impl ValidateArguments for WriteTextArgs {
    fn validate(&self) -> Result<(), String> {
        validate_path(&self.path)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PathArgs {
    pub path: String,
}

impl ValidateArguments for PathArgs {
    fn validate(&self) -> Result<(), String> {
        validate_path(&self.path)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HashArgs {
    pub path: String,
    #[serde(default = "default_hash_bytes")]
    pub max_bytes: u64,
}

impl ValidateArguments for HashArgs {
    fn validate(&self) -> Result<(), String> {
        validate_path(&self.path)?;
        if self.max_bytes > FILE_HASH_MAX_BYTES {
            return Err(format!(
                "max_bytes must be in range 0..={FILE_HASH_MAX_BYTES}"
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PidsArgs {
    pub filter: Option<String>,
    pub cursor: Option<String>,
    #[serde(default = "default_pid_limit")]
    pub limit: usize,
}

impl ValidateArguments for PidsArgs {
    fn validate(&self) -> Result<(), String> {
        if !(1..=MAX_PID_RESULTS).contains(&self.limit) {
            return Err(format!("limit must be in range 1..={MAX_PID_RESULTS}"));
        }
        if let Some(cursor) = &self.cursor
            && cursor.parse::<u32>().ok().filter(|pid| *pid > 0).is_none()
        {
            return Err("cursor must be a positive PID".into());
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PidArgs {
    pub pid: i32,
}

impl ValidateArguments for PidArgs {
    fn validate(&self) -> Result<(), String> {
        if self.pid <= 0 {
            Err("pid must be greater than zero".into())
        } else {
            Ok(())
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KillArgs {
    pub pid: i32,
    #[serde(default = "default_signal")]
    pub signal: i32,
}

impl ValidateArguments for KillArgs {
    fn validate(&self) -> Result<(), String> {
        PidArgs { pid: self.pid }.validate()?;
        if !(1..=64).contains(&self.signal) {
            return Err("signal must be in range 1..=64".into());
        }
        Ok(())
    }
}

fn default_read_bytes() -> usize {
    READ_TEXT_MAX_BYTES
}
fn default_line_bytes() -> usize {
    256 * 1024
}
fn default_start_line() -> u64 {
    1
}
fn default_tail_bytes() -> usize {
    256 * 1024
}
fn default_tail_lines() -> usize {
    100
}
fn default_hash_bytes() -> u64 {
    FILE_HASH_MAX_BYTES
}
fn default_pid_limit() -> usize {
    MAX_PID_RESULTS
}
fn default_signal() -> i32 {
    15
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn shared_arguments_reject_out_of_range_values() {
        let read: ReadTextArgs = serde_json::from_value(json!({"path":"/a"})).unwrap();
        assert_eq!(read.max_bytes, READ_TEXT_MAX_BYTES);
        assert!(read.validate().is_ok());
        assert!(
            serde_json::from_value::<ReadTextArgs>(
                json!({"path":"/a","max_bytes":READ_TEXT_MAX_BYTES+1})
            )
            .unwrap()
            .validate()
            .is_err()
        );
        assert!(serde_json::from_value::<ReadTextArgs>(json!({"path":""})).is_ok());
        assert!(
            ReadTextArgs {
                path: "".into(),
                offset: 0,
                max_bytes: 1
            }
            .validate()
            .is_err()
        );
        assert!(serde_json::from_value::<ReadTextArgs>(json!({"path":"/a","x":1})).is_err());

        let tail: TailTextArgs = serde_json::from_value(json!({"path":"/a"})).unwrap();
        assert_eq!(tail.lines, 100);
        assert!(
            TailTextArgs {
                path: "/a".into(),
                lines: MAX_TAIL_LINES + 1,
                max_bytes: 1
            }
            .validate()
            .is_err()
        );

        let lines: ReadFileLinesArgs = serde_json::from_value(json!({"path":"/a"})).unwrap();
        assert_eq!(lines.start_line, 1);
        assert_eq!(lines.max_bytes, 256 * 1024);
        assert!(
            ReadFileLinesArgs {
                path: "/a".into(),
                start_line: 0,
                end_line: None,
                max_bytes: 1
            }
            .validate()
            .is_err()
        );
        assert!(
            ReadFileLinesArgs {
                path: "/a".into(),
                start_line: 5,
                end_line: Some(3),
                max_bytes: 1
            }
            .validate()
            .is_err()
        );
        assert!(
            ReadFileLinesArgs {
                path: "/a".into(),
                start_line: 1,
                end_line: Some(READ_FILE_LINES_MAX_LINES + 1),
                max_bytes: 1
            }
            .validate()
            .is_err()
        );
        assert!(
            ReadFileLinesArgs {
                path: "/a".into(),
                start_line: 1,
                end_line: Some(200),
                max_bytes: READ_FILE_LINES_MAX_BYTES + 1
            }
            .validate()
            .is_err()
        );

        let hash: HashArgs = serde_json::from_value(json!({"path":"/a"})).unwrap();
        assert_eq!(hash.max_bytes, FILE_HASH_MAX_BYTES);
        assert!(
            HashArgs {
                path: "/a".into(),
                max_bytes: FILE_HASH_MAX_BYTES + 1
            }
            .validate()
            .is_err()
        );

        let pids: PidsArgs = serde_json::from_value(json!({})).unwrap();
        assert_eq!(pids.limit, MAX_PID_RESULTS);
        assert!(
            PidsArgs {
                filter: None,
                cursor: Some("0".into()),
                limit: 1
            }
            .validate()
            .is_err()
        );
        assert!(
            PidsArgs {
                filter: None,
                cursor: None,
                limit: 0
            }
            .validate()
            .is_err()
        );

        assert!(KillArgs { pid: 0, signal: 15 }.validate().is_err());
        assert!(KillArgs { pid: 1, signal: 65 }.validate().is_err());
        assert!(KillArgs { pid: 1, signal: 15 }.validate().is_ok());
    }
}
