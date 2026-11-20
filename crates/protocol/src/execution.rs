//! Shared argument decoding and validation for command execution tools.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::arguments::ValidateArguments;

pub const DEFAULT_COMMAND_TIMEOUT_MS: u64 = 10_000;
pub const MAX_COMMAND_TIMEOUT_MS: u64 = 300_000;
pub const MAX_SHELL_COMMAND_BYTES: usize = 256 * 1024;
pub const MAX_SHELL_ENV_ENTRIES: usize = 128;
pub const MAX_SHELL_ENV_BYTES: usize = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecArgs {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default = "default_command_timeout")]
    pub timeout_ms: u64,
}

impl ValidateArguments for ExecArgs {
    fn validate(&self) -> Result<(), String> {
        validate_exec(
            &self.program,
            &self.args,
            self.cwd.as_deref(),
            &self.env,
            self.timeout_ms,
        )
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShExecArgs {
    pub command: String,
    #[serde(default = "default_command_timeout")]
    pub timeout_ms: u64,
}

impl ValidateArguments for ShExecArgs {
    fn validate(&self) -> Result<(), String> {
        if self.command.is_empty() || self.command.contains('\0') {
            return Err("command must be non-empty without NUL".into());
        }
        if self.command.len() > MAX_SHELL_COMMAND_BYTES {
            return Err(format!(
                "command must be at most {MAX_SHELL_COMMAND_BYTES} UTF-8 bytes"
            ));
        }
        if self.timeout_ms > MAX_COMMAND_TIMEOUT_MS {
            return Err(format!(
                "timeout_ms must be in range 0..={MAX_COMMAND_TIMEOUT_MS}"
            ));
        }
        Ok(())
    }
}

pub fn validate_environment(env: &BTreeMap<String, String>) -> Result<(), String> {
    if env.len() > MAX_SHELL_ENV_ENTRIES
        || env
            .iter()
            .map(|(name, value)| name.len() + value.len())
            .sum::<usize>()
            > MAX_SHELL_ENV_BYTES
    {
        return Err(format!(
            "env must have at most {MAX_SHELL_ENV_ENTRIES} entries and {MAX_SHELL_ENV_BYTES} UTF-8 bytes"
        ));
    }
    if env
        .iter()
        .any(|(name, value)| name.is_empty() || name.contains(['\0', '=']) || value.contains('\0'))
    {
        return Err("environment names must be non-empty without NUL or '=' and values must not contain NUL".into());
    }
    Ok(())
}

pub fn validate_exec(
    program: &str,
    args: &[String],
    cwd: Option<&str>,
    env: &BTreeMap<String, String>,
    timeout_ms: u64,
) -> Result<(), String> {
    validate_program(program, args, cwd)?;
    validate_environment(env)?;
    if timeout_ms > MAX_COMMAND_TIMEOUT_MS {
        return Err(format!(
            "timeout_ms must be in range 0..={MAX_COMMAND_TIMEOUT_MS}"
        ));
    }
    Ok(())
}

pub fn validate_program(program: &str, args: &[String], cwd: Option<&str>) -> Result<(), String> {
    if program.is_empty() || program.contains('\0') {
        return Err("program must be non-empty without NUL".into());
    }
    if args.iter().any(|arg| arg.contains('\0')) {
        return Err("args must not contain NUL".into());
    }
    if cwd.is_some_and(|cwd| cwd.is_empty() || cwd.contains('\0')) {
        return Err("cwd must be non-empty without NUL".into());
    }
    Ok(())
}

fn default_command_timeout() -> u64 {
    DEFAULT_COMMAND_TIMEOUT_MS
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn exec_contract_rejects_nul_and_out_of_range_timeouts() {
        let defaults: ExecArgs = serde_json::from_value(json!({"program":"sh"})).unwrap();
        assert_eq!(defaults.timeout_ms, DEFAULT_COMMAND_TIMEOUT_MS);
        assert!(defaults.validate().is_ok());
        for bad in [
            json!({"program":"\u{0}bad"}),
            json!({"program":"sh","args":["a\u{0}b"]}),
            json!({"program":"sh","cwd":""}),
            json!({"program":"sh","env":{"A=B":"x"}}),
            json!({"program":"sh","env":{"X":"x".repeat(MAX_SHELL_ENV_BYTES)}}),
            json!({"program":"sh","timeout_ms":MAX_COMMAND_TIMEOUT_MS+1}),
        ] {
            assert!(
                serde_json::from_value::<ExecArgs>(bad)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        // Unknown fields are rejected at decode time, before validation.
        assert!(serde_json::from_value::<ExecArgs>(json!({"program":"sh","extra":true})).is_err());
    }

    #[test]
    fn shell_contract_rejects_oversized_or_empty_commands() {
        let defaults: ShExecArgs = serde_json::from_value(json!({"command":"echo ok"})).unwrap();
        assert_eq!(defaults.timeout_ms, DEFAULT_COMMAND_TIMEOUT_MS);
        assert!(defaults.validate().is_ok());
        for bad in [
            json!({"command":""}),
            json!({"command":"bad\u{0}script"}),
            json!({"command":"x".repeat(MAX_SHELL_COMMAND_BYTES+1)}),
            json!({"command":"echo ok","timeout_ms":MAX_COMMAND_TIMEOUT_MS+1}),
        ] {
            assert!(
                serde_json::from_value::<ShExecArgs>(bad)
                    .unwrap()
                    .validate()
                    .is_err()
            );
        }
        assert!(
            serde_json::from_value::<ShExecArgs>(json!({"command":"echo ok","extra":true}))
                .is_err()
        );
    }
}
