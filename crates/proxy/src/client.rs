use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use remote_android_protocol::{
    DEFAULT_CHUNK_BYTES, DEFAULT_CONNECT_TIMEOUT, DEFAULT_HEALTH_CHECK_AFTER,
    DEFAULT_HEALTH_CHECK_TIMEOUT, DEFAULT_MAX_CONTROL_BYTES, DEFAULT_TRANSFER_IDLE_TIMEOUT,
    DownloadRequest, FrameType, INTERNAL_PING_OPERATION, RemoteError, RemoteRequest,
    RemoteResponse, Session, SessionOptions, TransferEnd, TransferMetadata, UploadRequest,
    hex_lower,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

mod error;
pub use error::ClientError;

pub struct RemoteClient {
    remote: SocketAddrV4,
    timeout: Duration,
    max_transfer_bytes: u64,
    psk: Vec<u8>,
    session: Option<Session>,
    next_request_id: u64,
    operation_attempts: u64,
    last_activity: Option<Instant>,
    health_check_after: Duration,
    last_success_at_ms: Option<u64>,
    last_error: Option<Value>,
    last_probe: Option<Value>,
    last_agent_info: Option<Value>,
    rebooting: bool,
}

impl RemoteClient {
    pub fn new(
        remote: SocketAddrV4,
        timeout: Duration,
        max_transfer_bytes: u64,
        psk: Vec<u8>,
    ) -> Self {
        Self {
            remote,
            timeout,
            max_transfer_bytes,
            psk,
            session: None,
            next_request_id: 1,
            operation_attempts: 0,
            last_activity: None,
            health_check_after: DEFAULT_HEALTH_CHECK_AFTER,
            last_success_at_ms: None,
            last_error: None,
            last_probe: None,
            last_agent_info: None,
            rebooting: false,
        }
    }

    pub(crate) fn operation_attempts(&self) -> u64 {
        self.operation_attempts
    }

    pub fn remote_status(&self) -> Value {
        json!({
            "ip": self.remote.ip().to_string(),
            "port": self.remote.port(),
            "address": self.remote.to_string(),
            "connected": self.session.is_some(),
            "connection_state": if self.session.is_some() { "cached" } else { "disconnected" },
            "lifecycle_state": if self.rebooting { "rebooting" } else { "ready" },
            "last_success_at_ms": self.last_success_at_ms,
            "last_error": self.last_error,
            "last_probe": self.last_probe,
            "agent_info": self.last_agent_info,
        })
    }

    pub fn set_remote(
        &mut self,
        ip: Option<Ipv4Addr>,
        port: Option<u16>,
    ) -> Result<Value, ClientError> {
        if ip.is_none() && port.is_none() {
            return Err(ClientError::local(
                "invalid_params",
                "at least one of ip or port must be provided",
            ));
        }
        if port == Some(0) {
            return Err(ClientError::local(
                "invalid_params",
                "port must be in range 1..=65535",
            ));
        }
        let remote = SocketAddrV4::new(
            ip.unwrap_or(*self.remote.ip()),
            port.unwrap_or(self.remote.port()),
        );
        if remote != self.remote {
            self.remote = remote;
            self.reset_connection_state();
        }
        Ok(self.remote_status())
    }

    fn reset_connection_state(&mut self) {
        self.session = None;
        self.last_activity = None;
        self.last_success_at_ms = None;
        self.last_error = None;
        self.last_probe = None;
        self.last_agent_info = None;
        self.rebooting = false;
    }

    pub fn call(&mut self, operation: &str, arguments: Value) -> Result<Value, ClientError> {
        let payload = encode_request(operation, &arguments)?;
        self.prepare_connection()?;
        let request_id = self.allocate_request_id()?;
        self.operation_attempts = self.operation_attempts.saturating_add(1);
        let result = (|| {
            let session = self.session.as_mut().expect("connected");
            session
                .send(FrameType::Request, request_id, &payload)
                .map_err(protocol_error)?;
            receive_remote_response(session, request_id)
        })();
        let result = self.finish_operation(result.map_err(ClientError::during_request), true);
        if operation == "agent_info"
            && let Ok(agent_info) = &result
        {
            self.last_agent_info = Some(agent_info.clone());
        }
        result
    }

    pub fn remote_probe(&mut self, timeout_ms: u64) -> Value {
        self.probe(Duration::from_millis(timeout_ms))
    }

    pub fn wait_remote(
        &mut self,
        wait_for: Option<&str>,
        timeout_ms: u64,
        poll_interval_ms: u64,
        probe_timeout_ms: u64,
    ) -> Value {
        let effective_wait = wait_for.unwrap_or(if self.rebooting {
            "offline_then_online"
        } else {
            "online"
        });
        let previous_instance_id = self
            .last_agent_info
            .as_ref()
            .and_then(agent_instance_id)
            .map(str::to_string);
        let started = Instant::now();
        let deadline = started + Duration::from_millis(timeout_ms);
        let mut attempts = 0u64;
        let mut observed_offline = false;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let attempt_timeout = Duration::from_millis(probe_timeout_ms).min(remaining);
            if attempt_timeout.is_zero() {
                return self.wait_remote_result(
                    effective_wait,
                    false,
                    true,
                    observed_offline,
                    attempts,
                    started,
                );
            }
            attempts += 1;
            let probe = self.probe(attempt_timeout);
            let reachable = probe["reachable"].as_bool().unwrap_or(false);
            if !reachable {
                observed_offline = true;
            }
            let current_instance_id = probe["agent_info"]["runtime"]["instance_id"].as_str();
            let instance_changed = previous_instance_id
                .as_deref()
                .zip(current_instance_id)
                .is_some_and(|(previous, current)| previous != current);
            let reached = match effective_wait {
                "online" => reachable,
                "offline" => !reachable,
                "offline_then_online" => reachable && (observed_offline || instance_changed),
                _ => false,
            };
            if reached {
                if effective_wait == "offline_then_online" || instance_changed {
                    self.rebooting = false;
                }
                return self.wait_remote_result(
                    effective_wait,
                    true,
                    false,
                    observed_offline,
                    attempts,
                    started,
                );
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return self.wait_remote_result(
                    effective_wait,
                    false,
                    true,
                    observed_offline,
                    attempts,
                    started,
                );
            }
            thread::sleep(Duration::from_millis(poll_interval_ms).min(remaining));
        }
    }

    pub fn reboot(
        &mut self,
        delay_ms: u64,
        wait: bool,
        timeout_ms: u64,
        poll_interval_ms: u64,
        probe_timeout_ms: u64,
    ) -> Result<Value, ClientError> {
        let requested_at_ms = unix_time_ms();
        let fallback_instance = self
            .last_agent_info
            .as_ref()
            .and_then(agent_instance_id)
            .map(str::to_string);
        let response = self.call("reboot", json!({"delay_ms": delay_ms}));
        let (acknowledged, disconnect_observed, _agent_response) = match response {
            Ok(response) => (true, false, Some(response)),
            Err(error) if error.disconnected_during_request() => (false, true, None),
            Err(error) if error.kind == "connection_uncertain" => (false, false, None),
            Err(error) => return Err(error),
        };
        self.session = None;
        self.last_activity = None;
        self.rebooting = true;
        let wait_result = if wait {
            Some(self.wait_remote(
                Some("offline_then_online"),
                timeout_ms,
                poll_interval_ms,
                probe_timeout_ms,
            ))
        } else {
            None
        };
        Ok(json!({
            "accepted": true,
            "acknowledged": acknowledged,
            "disconnect_observed": disconnect_observed,
            "requested_at_ms": requested_at_ms,
            "delay_ms": delay_ms,
            "previous_instance_id": fallback_instance,
            "wait": wait_result,
        }))
    }

    pub fn upload(
        &mut self,
        local_path: &str,
        remote_path: &str,
        overwrite: bool,
        mode: Option<u32>,
        resume: bool,
    ) -> Result<Value, ClientError> {
        if local_path.is_empty() || remote_path.is_empty() {
            return Err(ClientError::local(
                "invalid_params",
                "local_path and remote_path must not be empty",
            ));
        }
        let path_metadata = fs::symlink_metadata(local_path)
            .map_err(|error| ClientError::local("io", format!("stat {local_path}: {error}")))?;
        if !path_metadata.file_type().is_file() {
            return Err(ClientError::local(
                "invalid_params",
                "local_path must be a regular file and not a symlink",
            ));
        }
        let mut file = File::open(local_path)
            .map_err(|error| ClientError::local("io", format!("open {local_path}: {error}")))?;
        let metadata = file
            .metadata()
            .map_err(|error| ClientError::local("io", format!("stat {local_path}: {error}")))?;
        let size = metadata.len();
        if size > self.max_transfer_bytes {
            return Err(ClientError::local(
                "invalid_params",
                format!("file exceeds transfer limit ({})", self.max_transfer_bytes),
            ));
        }
        if mode.is_some_and(|mode| mode > remote_android_protocol::MAX_UNIX_MODE) {
            return Err(ClientError::local(
                "invalid_params",
                "mode must be in range 0..=4095",
            ));
        }
        let sha256 = hash_file(&mut file, local_path, size)?;
        file.seek(SeekFrom::Start(0))
            .map_err(|error| ClientError::local("io", format!("seek {local_path}: {error}")))?;
        let request_payload = encode_request(
            "upload_file",
            &serde_json::to_value(UploadRequest {
                remote_path: remote_path.to_string(),
                size,
                sha256: sha256.clone(),
                overwrite,
                resume,
                mode,
            })
            .expect("serializable"),
        )?;
        self.prepare_connection()?;
        let request_id = self.allocate_request_id()?;
        self.operation_attempts = self.operation_attempts.saturating_add(1);
        let result = (|| {
            let session = self.session.as_mut().expect("connected");
            session
                .send(FrameType::Request, request_id, &request_payload)
                .map_err(protocol_error)?;
            let metadata = receive_transfer_metadata(session, request_id, size)?;
            if metadata.offset > size {
                return Err(ClientError::local(
                    "protocol",
                    "remote upload offset exceeds local file size",
                ));
            }
            let (mut digest, prefix_sha256) =
                hash_local_prefix(&mut file, metadata.offset, local_path)?;
            if metadata.offset > 0
                && !metadata
                    .prefix_sha256
                    .as_deref()
                    .is_some_and(|remote| remote.eq_ignore_ascii_case(&prefix_sha256))
            {
                return Err(ClientError::local(
                    "protocol",
                    "remote upload prefix SHA-256 does not match local file",
                ));
            }
            file.seek(SeekFrom::Start(metadata.offset))
                .map_err(|error| ClientError::local("io", format!("seek {local_path}: {error}")))?;
            let mut total = metadata.offset;
            let mut buffer = vec![0u8; DEFAULT_CHUNK_BYTES];
            loop {
                let read = file.read(&mut buffer).map_err(|error| {
                    ClientError::local("io", format!("read {local_path}: {error}"))
                })?;
                if read == 0 {
                    break;
                }
                session
                    .send(FrameType::Chunk, request_id, &buffer[..read])
                    .map_err(protocol_error)?;
                digest.update(&buffer[..read]);
                total += read as u64;
            }
            let actual_sha256 = hex_lower(digest.finalize());
            if !actual_sha256.eq_ignore_ascii_case(&sha256) {
                return Err(ClientError::local(
                    "invalid_params",
                    "local file changed while it was being uploaded",
                ));
            }
            session
                .send_json(
                    FrameType::End,
                    request_id,
                    &TransferEnd {
                        size: total,
                        sha256: actual_sha256.clone(),
                    },
                )
                .map_err(protocol_error)?;
            let remote = receive_remote_response(session, request_id)?;
            Ok(json!({
                "bytes_transferred": remote["bytes_transferred"],
                "size": remote["size"],
                "resumed_from": remote["resumed_from"],
                "sha256": remote["sha256"],
                "mode": remote["mode"],
                "source": local_path,
                "destination": remote_path
            }))
        })();
        self.finish_operation(result.map_err(ClientError::during_request), false)
    }

    pub fn download(
        &mut self,
        remote_path: &str,
        local_path: &str,
        overwrite: bool,
        resume: bool,
    ) -> Result<Value, ClientError> {
        if local_path.is_empty() || remote_path.is_empty() {
            return Err(ClientError::local(
                "invalid_params",
                "local_path and remote_path must not be empty",
            ));
        }
        let target = Path::new(local_path);
        if target.exists() && !overwrite {
            return Err(ClientError::local(
                "invalid_params",
                format!("destination already exists: {local_path}"),
            ));
        }
        if let Ok(metadata) = fs::symlink_metadata(target)
            && !metadata.file_type().is_file()
        {
            return Err(ClientError::local(
                "invalid_params",
                "local_path must be a regular file and not a symlink",
            ));
        }
        let partial = download_partial_path(target)?;
        let mut temp = open_download_partial(&partial, resume)?;
        let requested_offset = temp
            .metadata()
            .map_err(|error| {
                ClientError::local("io", format!("stat {}: {error}", partial.display()))
            })?
            .len();
        if requested_offset > self.max_transfer_bytes {
            return Err(ClientError::local(
                "invalid_params",
                "download partial file exceeds transfer limit",
            ));
        }
        let (prefix_digest, prefix_sha256) =
            hash_local_prefix(&mut temp, requested_offset, &partial.to_string_lossy())?;
        let request_payload = encode_request(
            "download_file",
            &serde_json::to_value(DownloadRequest {
                remote_path: remote_path.to_string(),
                offset: requested_offset,
                prefix_sha256: (requested_offset > 0).then_some(prefix_sha256.clone()),
            })
            .expect("serializable"),
        )?;
        self.prepare_connection()?;
        let request_id = self.allocate_request_id()?;
        self.operation_attempts = self.operation_attempts.saturating_add(1);
        let result = (|| {
            let session = self.session.as_mut().expect("connected");
            session
                .send(FrameType::Request, request_id, &request_payload)
                .map_err(protocol_error)?;
            let first = session.receive().map_err(protocol_error)?;
            check_request_id(&first, request_id)?;
            if first.kind == FrameType::Error {
                return Err(serde_json::from_slice::<RemoteError>(&first.payload)
                    .map_err(|error| ClientError::local("protocol", error.to_string()))?
                    .into());
            }
            if first.kind != FrameType::Response {
                return Err(ClientError::local("protocol", "expected download metadata"));
            }
            let metadata: TransferMetadata = serde_json::from_slice(&first.payload)
                .map_err(|error| ClientError::local("protocol", error.to_string()))?;
            if metadata.size > self.max_transfer_bytes {
                return Err(ClientError::local(
                    "invalid_params",
                    format!("file exceeds transfer limit ({})", self.max_transfer_bytes),
                ));
            }
            if metadata.offset != 0 && metadata.offset != requested_offset {
                return Err(ClientError::local(
                    "protocol",
                    "remote returned an unexpected download offset",
                ));
            }
            if metadata.offset > 0
                && !metadata
                    .prefix_sha256
                    .as_deref()
                    .is_some_and(|remote| remote.eq_ignore_ascii_case(&prefix_sha256))
            {
                return Err(ClientError::local(
                    "protocol",
                    "remote download prefix SHA-256 acknowledgement mismatch",
                ));
            }
            if metadata.offset == 0 {
                temp.set_len(0).map_err(|error| {
                    ClientError::local("io", format!("truncate {}: {error}", partial.display()))
                })?;
            }
            temp.seek(SeekFrom::Start(metadata.offset))
                .map_err(|error| {
                    ClientError::local("io", format!("seek {}: {error}", partial.display()))
                })?;
            let mut digest = if metadata.offset == requested_offset {
                prefix_digest
            } else {
                Sha256::new()
            };
            let mut total = metadata.offset;
            loop {
                let frame = session
                    .receive_with_idle_timeout(Some(DEFAULT_TRANSFER_IDLE_TIMEOUT))
                    .map_err(protocol_error)?;
                check_request_id(&frame, request_id)?;
                match frame.kind {
                    FrameType::Chunk => {
                        total = total
                            .checked_add(frame.payload.len() as u64)
                            .ok_or_else(|| {
                                ClientError::local("protocol", "transfer size overflow")
                            })?;
                        if total > metadata.size || total > self.max_transfer_bytes {
                            return Err(ClientError::local(
                                "protocol",
                                "download exceeded declared size",
                            ));
                        }
                        temp.write_all(&frame.payload).map_err(|error| {
                            ClientError::local("io", format!("write {local_path}: {error}"))
                        })?;
                        digest.update(&frame.payload);
                    }
                    FrameType::End => {
                        let end: TransferEnd = serde_json::from_slice(&frame.payload)
                            .map_err(|error| ClientError::local("protocol", error.to_string()))?;
                        let sha256 = hex_lower(digest.finalize());
                        if total != metadata.size || end.size != total || end.sha256 != sha256 {
                            return Err(ClientError::local(
                                "protocol",
                                "download length or SHA-256 mismatch",
                            ));
                        }
                        temp.flush()
                            .and_then(|_| temp.sync_all())
                            .map_err(|error| {
                                ClientError::local("io", format!("flush {local_path}: {error}"))
                            })?;
                        preserve_local_mode(target, &partial)
                            .map_err(ClientError::after_response)?;
                        drop(temp);
                        persist_local(&partial, target, overwrite)
                            .map_err(ClientError::after_response)?;
                        return Ok(json!({
                            "bytes_transferred": total - metadata.offset,
                            "size": total,
                            "resumed_from": metadata.offset,
                            "sha256": sha256,
                            "source": remote_path,
                            "destination": local_path
                        }));
                    }
                    FrameType::Error => {
                        return Err(serde_json::from_slice::<RemoteError>(&frame.payload)
                            .map_err(|error| ClientError::local("protocol", error.to_string()))?
                            .into());
                    }
                    _ => {
                        return Err(ClientError::local(
                            "protocol",
                            "unexpected frame during download",
                        ));
                    }
                }
            }
        })();
        let result = self.finish_operation(result.map_err(ClientError::during_request), false);
        if result.is_err() && !resume {
            let _ = fs::remove_file(&partial);
        }
        result
    }

    fn probe(&mut self, timeout: Duration) -> Value {
        let started = Instant::now();
        let connection_reused = self.session.is_some();
        let first = if self.session.is_some() {
            self.ping_current_session(timeout)
        } else {
            self.ensure_connected_with(timeout)
                .and_then(|_| self.ping_current_session(timeout))
        };
        let result = match first {
            Ok(agent_info) => Ok(agent_info),
            Err(first_error) if connection_reused => {
                self.session = None;
                self.last_activity = None;
                let remaining = timeout.saturating_sub(started.elapsed());
                if remaining.is_zero() {
                    Err(first_error)
                } else {
                    self.ensure_connected_with(remaining)
                        .and_then(|_| self.ping_current_session(remaining))
                }
            }
            Err(error) => Err(error),
        };
        let probed_at_ms = unix_time_ms();
        let latency_ms = duration_ms(started.elapsed());
        let probe = match result {
            Ok(agent_info) => {
                self.last_success_at_ms = Some(probed_at_ms);
                self.last_error = None;
                self.last_agent_info = Some(agent_info.clone());
                json!({
                    "address": self.remote.to_string(),
                    "reachable": true,
                    "connected": true,
                    "connection_reused": connection_reused,
                    "latency_ms": latency_ms,
                    "probed_at_ms": probed_at_ms,
                    "agent_info": agent_info,
                    "error": null
                })
            }
            Err(error) => {
                self.session = None;
                self.last_activity = None;
                let error_value = error.details();
                self.last_error = Some(error_value.clone());
                json!({
                    "address": self.remote.to_string(),
                    "reachable": false,
                    "connected": false,
                    "connection_reused": connection_reused,
                    "latency_ms": latency_ms,
                    "probed_at_ms": probed_at_ms,
                    "agent_info": null,
                    "error": error_value
                })
            }
        };
        self.last_probe = Some(probe.clone());
        probe
    }

    fn wait_remote_result(
        &self,
        wait_for: &str,
        reached: bool,
        timed_out: bool,
        observed_offline: bool,
        attempts: u64,
        started: Instant,
    ) -> Value {
        json!({
            "address": self.remote.to_string(),
            "wait_for": wait_for,
            "reached": reached,
            "timed_out": timed_out,
            "observed_offline": observed_offline,
            "attempts": attempts,
            "elapsed_ms": duration_ms(started.elapsed()),
            "connected": self.session.is_some(),
            "connection_state": if self.session.is_some() { "cached" } else { "disconnected" },
            "last_probe": self.last_probe,
            "agent_info": self.last_agent_info,
        })
    }

    fn prepare_connection(&mut self) -> Result<(), ClientError> {
        self.ensure_connected()?;
        let needs_health_check = self
            .last_activity
            .is_some_and(|last_activity| last_activity.elapsed() >= self.health_check_after);
        if needs_health_check
            && self
                .ping_current_session(DEFAULT_HEALTH_CHECK_TIMEOUT)
                .is_err()
        {
            self.session = None;
            self.last_activity = None;
            self.ensure_connected()?;
        }
        Ok(())
    }

    fn ensure_connected(&mut self) -> Result<(), ClientError> {
        self.ensure_connected_with(DEFAULT_CONNECT_TIMEOUT)
    }

    fn ensure_connected_with(&mut self, connect_timeout: Duration) -> Result<(), ClientError> {
        if self.session.is_none() {
            let mut options = SessionOptions::proxy(self.timeout);
            let phase_timeout = (connect_timeout / 2).max(Duration::from_millis(1));
            options.connect_timeout = phase_timeout;
            options.handshake_timeout = phase_timeout;
            self.session = Some(
                Session::connect(
                    SocketAddr::V4(self.remote),
                    &self.psk,
                    options,
                    DEFAULT_MAX_CONTROL_BYTES,
                )
                .map_err(connection_error)?,
            );
            self.last_activity = Some(Instant::now());
        }
        Ok(())
    }

    fn ping_current_session(&mut self, timeout: Duration) -> Result<Value, ClientError> {
        let request_id = self.allocate_request_id()?;
        let session = self.session.as_mut().expect("connected");
        session
            .send_json(
                FrameType::Request,
                request_id,
                &RemoteRequest {
                    operation: INTERNAL_PING_OPERATION.to_string(),
                    arguments: Value::Null,
                },
            )
            .map_err(health_check_error)?;
        let frame = session
            .receive_with_idle_timeout(Some(timeout))
            .map_err(health_check_error)?;
        check_request_id(&frame, request_id)?;
        let agent_info = match frame.kind {
            FrameType::Response => {
                let response = serde_json::from_slice::<RemoteResponse>(&frame.payload)
                    .map_err(|error| ClientError::local("protocol", error.to_string()))?;
                if response.ok {
                    response.result.unwrap_or(Value::Null)
                } else {
                    return Err(response
                        .error
                        .unwrap_or(RemoteError {
                            kind: "remote".to_string(),
                            message: "health check failed".to_string(),
                        })
                        .into());
                }
            }
            FrameType::Error => {
                return Err(serde_json::from_slice::<RemoteError>(&frame.payload)
                    .map_err(|error| ClientError::local("protocol", error.to_string()))?
                    .into());
            }
            _ => {
                return Err(ClientError::local(
                    "protocol",
                    "unexpected health check response frame",
                ));
            }
        };
        if agent_info["name"] != "remote-android-agent"
            || agent_info["runtime"]["instance_id"].as_str().is_none()
            || agent_info["supported_operations"].as_array().is_none()
        {
            return Err(ClientError::local(
                "incompatible_agent",
                "health check did not return RemoteAndroid agent identity and capabilities",
            ));
        }
        self.last_activity = Some(Instant::now());
        self.last_agent_info = Some(agent_info.clone());
        Ok(agent_info)
    }

    fn finish_operation<T>(
        &mut self,
        result: Result<T, ClientError>,
        reuse_remote_error: bool,
    ) -> Result<T, ClientError> {
        match &result {
            Ok(_) => {
                self.last_activity = Some(Instant::now());
                self.last_success_at_ms = Some(unix_time_ms());
                self.last_error = None;
            }
            Err(error) => {
                if reuse_remote_error && error.reusable_reply() {
                    self.last_activity = Some(Instant::now());
                } else {
                    self.session = None;
                    self.last_activity = None;
                }
                self.last_error = Some(error.details());
            }
        }
        result
    }

    fn allocate_request_id(&mut self) -> Result<u64, ClientError> {
        let id = self.next_request_id;
        self.next_request_id = self
            .next_request_id
            .checked_add(1)
            .ok_or_else(|| ClientError::local("protocol", "request id exhausted"))?;
        Ok(id)
    }
}

fn agent_instance_id(agent_info: &Value) -> Option<&str> {
    agent_info["runtime"]["instance_id"].as_str()
}

fn unix_time_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

fn duration_ms(duration: Duration) -> u64 {
    duration.as_millis().try_into().unwrap_or(u64::MAX)
}

fn receive_remote_response(session: &mut Session, request_id: u64) -> Result<Value, ClientError> {
    let frame = session.receive().map_err(protocol_error)?;
    check_request_id(&frame, request_id)?;
    match frame.kind {
        FrameType::Response => {
            let response: RemoteResponse = serde_json::from_slice(&frame.payload)
                .map_err(|error| ClientError::local("protocol", error.to_string()))?;
            if response.ok {
                Ok(response.result.unwrap_or(Value::Null))
            } else {
                Err(response
                    .error
                    .unwrap_or(RemoteError {
                        kind: "remote".to_string(),
                        message: "remote operation failed".to_string(),
                    })
                    .into())
            }
        }
        FrameType::Error => Err(serde_json::from_slice::<RemoteError>(&frame.payload)
            .map_err(|error| ClientError::local("protocol", error.to_string()))?
            .into()),
        _ => Err(ClientError::local("protocol", "unexpected response frame")),
    }
}

fn receive_transfer_metadata(
    session: &mut Session,
    request_id: u64,
    expected_size: u64,
) -> Result<TransferMetadata, ClientError> {
    let frame = session.receive().map_err(protocol_error)?;
    check_request_id(&frame, request_id)?;
    match frame.kind {
        FrameType::Response => {
            let metadata: TransferMetadata = serde_json::from_slice(&frame.payload)
                .map_err(|error| ClientError::local("protocol", error.to_string()))?;
            if metadata.size != expected_size {
                return Err(ClientError::local(
                    "protocol",
                    "remote upload size acknowledgement mismatch",
                ));
            }
            Ok(metadata)
        }
        FrameType::Error => Err(serde_json::from_slice::<RemoteError>(&frame.payload)
            .map_err(|error| ClientError::local("protocol", error.to_string()))?
            .into()),
        _ => Err(ClientError::local(
            "protocol",
            "expected upload acknowledgement",
        )),
    }
}

fn check_request_id(
    frame: &remote_android_protocol::Frame,
    expected: u64,
) -> Result<(), ClientError> {
    if frame.request_id == expected {
        Ok(())
    } else {
        Err(ClientError::local("protocol", "request id mismatch"))
    }
}

fn protocol_error(error: remote_android_protocol::ProtocolError) -> ClientError {
    if let remote_android_protocol::ProtocolError::Io(io) = &error {
        let disconnected = matches!(
            io.kind(),
            std::io::ErrorKind::UnexpectedEof
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::NotConnected
        );
        ClientError::transport(
            "connection_uncertain",
            format!("remote connection failed; request was not replayed: {error}"),
            true,
        )
        .with_disconnect(disconnected)
    } else {
        ClientError::protocol(format!(
            "remote protocol failed; request was not replayed: {error}"
        ))
    }
}

fn connection_error(error: remote_android_protocol::ProtocolError) -> ClientError {
    ClientError::transport(
        "connection_unavailable",
        format!("could not establish remote connection; request was not sent: {error}"),
        false,
    )
}

fn health_check_error(error: remote_android_protocol::ProtocolError) -> ClientError {
    ClientError::transport(
        "connection_unavailable",
        format!("health check failed: {error}"),
        false,
    )
}

fn encode_request(operation: &str, arguments: &Value) -> Result<Vec<u8>, ClientError> {
    #[derive(serde::Serialize)]
    struct Request<'a> {
        operation: &'a str,
        arguments: &'a Value,
    }
    remote_android_protocol::encoding::to_vec_bounded(
        &Request {
            operation,
            arguments,
        },
        DEFAULT_MAX_CONTROL_BYTES,
    )
    .map_err(|error| ClientError::local("invalid_params", error.to_string()))
}

fn persist_local(source: &Path, target: &Path, overwrite: bool) -> Result<(), ClientError> {
    if target.exists() && !overwrite {
        return Err(ClientError::local(
            "invalid_params",
            format!("destination already exists: {}", target.display()),
        ));
    }
    fs::rename(source, target).map_err(|error| {
        ClientError::local("io", format!("persist {}: {error}", target.display()))
    })?;
    #[cfg(unix)]
    {
        let parent = target.parent().unwrap_or(Path::new("."));
        File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| {
                ClientError::local(
                    "io",
                    format!("sync directory {}: {error}", parent.display()),
                )
            })?;
    }
    Ok(())
}

fn preserve_local_mode(target: &Path, temporary: &Path) -> Result<(), ClientError> {
    #[cfg(not(unix))]
    let _ = (target, temporary);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        if let Ok(metadata) = target.metadata() {
            fs::set_permissions(temporary, fs::Permissions::from_mode(metadata.mode())).map_err(
                |error| {
                    ClientError::local("io", format!("preserve {} mode: {error}", target.display()))
                },
            )?;
        }
    }
    Ok(())
}

fn download_partial_path(target: &Path) -> Result<PathBuf, ClientError> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ClientError::local("invalid_params", "local_path must name a UTF-8 file"))?;
    Ok(parent.join(format!(".remoteandroid-download-{name}.part")))
}

fn open_download_partial(path: &Path, resume: bool) -> Result<File, ClientError> {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if !metadata.file_type().is_file() {
            return Err(ClientError::local(
                "invalid_params",
                "download partial path is not a regular file",
            ));
        }
        if !resume {
            fs::remove_file(path).map_err(|error| {
                ClientError::local(
                    "io",
                    format!("remove stale partial {}: {error}", path.display()),
                )
            })?;
        }
    }
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|error| ClientError::local("io", format!("open {}: {error}", path.display())))
}

fn hash_file(file: &mut File, display: &str, expected_size: u64) -> Result<String, ClientError> {
    let (digest, _) = hash_local_prefix(file, expected_size, display)?;
    Ok(hex_lower(digest.finalize()))
}

fn hash_local_prefix(
    file: &mut File,
    length: u64,
    display: &str,
) -> Result<(Sha256, String), ClientError> {
    file.seek(SeekFrom::Start(0))
        .map_err(|error| ClientError::local("io", format!("seek {display}: {error}")))?;
    let mut digest = Sha256::new();
    let mut remaining = length;
    let mut buffer = [0u8; 64 * 1024];
    while remaining > 0 {
        let limit = buffer.len().min(remaining as usize);
        let read = file
            .read(&mut buffer[..limit])
            .map_err(|error| ClientError::local("io", format!("read {display}: {error}")))?;
        if read == 0 {
            return Err(ClientError::local(
                "io",
                format!("{display} became shorter while hashing"),
            ));
        }
        digest.update(&buffer[..read]);
        remaining -= read as u64;
    }
    let sha256 = hex_lower(digest.clone().finalize());
    Ok((digest, sha256))
}
