use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use remote_android_protocol::{
    DEFAULT_CHUNK_BYTES, DEFAULT_HANDSHAKE_TIMEOUT, DEFAULT_MAX_CONTROL_BYTES,
    DEFAULT_TRANSFER_IDLE_TIMEOUT, DownloadRequest, FrameType, INTERNAL_PING_OPERATION,
    ProtocolError, RemoteError, RemoteRequest, RemoteResponse, Session, SessionOptions,
    TransferEnd, TransferMetadata, UploadRequest, hex_lower,
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::dispatch;
use crate::error::AgentError;
use crate::info;
use crate::tools::file_ops::set_optional_mode;
use crate::tools::files::{
    ensure_regular_file, normalized_path, persist_path_replace, preserve_existing_mode,
};
use crate::tools::jobs::JobManager;

const MAX_PENDING_CONNECTIONS: usize = 4;
const MAX_CONNECTION_HANDLERS: usize = MAX_PENDING_CONNECTIONS + 1;
const ACCEPT_POLL_INTERVAL: Duration = Duration::from_millis(20);

type ServiceError = Box<dyn std::error::Error + Send + Sync>;

struct ManagedConnection {
    id: u64,
    busy: bool,
    shutdown: TcpStream,
}

struct ConnectionState {
    next_id: u64,
    shutting_down: bool,
    pending: HashMap<u64, TcpStream>,
    active: Option<ManagedConnection>,
}

struct ConnectionManager {
    state: Mutex<ConnectionState>,
}

struct CandidateConnection {
    id: u64,
    manager: Arc<ConnectionManager>,
    registered: bool,
}

struct ManagementLease {
    id: u64,
    manager: Arc<ConnectionManager>,
}

struct RequestGuard {
    id: u64,
    manager: Arc<ConnectionManager>,
}

enum ClaimOutcome {
    Active(ManagementLease),
    Busy(CandidateConnection),
    Unavailable,
}

impl ConnectionManager {
    fn new() -> Self {
        Self {
            state: Mutex::new(ConnectionState {
                next_id: 1,
                shutting_down: false,
                pending: HashMap::new(),
                active: None,
            }),
        }
    }

    fn register_candidate(
        self: &Arc<Self>,
        stream: &TcpStream,
    ) -> std::io::Result<Option<CandidateConnection>> {
        let shutdown = stream.try_clone()?;
        let mut state = lock(&self.state);
        if state.shutting_down || state.pending.len() >= MAX_PENDING_CONNECTIONS {
            return Ok(None);
        }
        let id = state.next_id;
        state.next_id = state
            .next_id
            .checked_add(1)
            .ok_or_else(|| std::io::Error::other("connection id space exhausted"))?;
        state.pending.insert(id, shutdown);
        Ok(Some(CandidateConnection {
            id,
            manager: Arc::clone(self),
            registered: true,
        }))
    }

    #[allow(dead_code)]
    fn shutdown_all(&self) {
        let streams = {
            let mut state = lock(&self.state);
            state.shutting_down = true;
            let mut streams: Vec<_> = state.pending.drain().map(|(_, stream)| stream).collect();
            if let Some(active) = state.active.take() {
                streams.push(active.shutdown);
            }
            streams
        };
        for stream in streams {
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}

impl CandidateConnection {
    fn claim(mut self) -> ClaimOutcome {
        let (lease, superseded) = {
            let mut state = lock(&self.manager.state);
            if state.shutting_down || !state.pending.contains_key(&self.id) {
                return ClaimOutcome::Unavailable;
            }
            if state.active.as_ref().is_some_and(|active| active.busy) {
                drop(state);
                return ClaimOutcome::Busy(self);
            }
            let shutdown = state
                .pending
                .remove(&self.id)
                .expect("registered candidate");
            let superseded = state.active.replace(ManagedConnection {
                id: self.id,
                busy: false,
                shutdown,
            });
            self.registered = false;
            (
                ManagementLease {
                    id: self.id,
                    manager: Arc::clone(&self.manager),
                },
                superseded,
            )
        };
        if let Some(superseded) = superseded {
            let _ = superseded.shutdown.shutdown(Shutdown::Both);
        }
        ClaimOutcome::Active(lease)
    }
}

impl Drop for CandidateConnection {
    fn drop(&mut self) {
        if self.registered {
            lock(&self.manager.state).pending.remove(&self.id);
        }
    }
}

impl ManagementLease {
    fn begin_request(&self) -> Option<RequestGuard> {
        let mut state = lock(&self.manager.state);
        let active = state.active.as_mut()?;
        if active.id != self.id || active.busy {
            return None;
        }
        active.busy = true;
        Some(RequestGuard {
            id: self.id,
            manager: Arc::clone(&self.manager),
        })
    }
}

impl Drop for ManagementLease {
    fn drop(&mut self) {
        let mut state = lock(&self.manager.state);
        if state
            .active
            .as_ref()
            .is_some_and(|active| active.id == self.id)
        {
            state.active = None;
        }
    }
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        let mut state = lock(&self.manager.state);
        if let Some(active) = state.active.as_mut()
            && active.id == self.id
        {
            active.busy = false;
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn serve(
    listener: TcpListener,
    max_transfer_bytes: u64,
    psk: Arc<Vec<u8>>,
) -> Result<(), ServiceError> {
    listener.set_nonblocking(true)?;
    let manager = Arc::new(ConnectionManager::new());
    let jobs = Arc::new(JobManager::new());
    let mut handlers: Vec<JoinHandle<()>> = Vec::new();
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Err(error) = stream.set_nonblocking(false) {
                    eprintln!("connection blocking mode setup failed: {error}");
                    continue;
                }
                reap_finished_handlers(&mut handlers);
                if handlers.len() >= MAX_CONNECTION_HANDLERS {
                    let _ = stream.shutdown(Shutdown::Both);
                    continue;
                }
                let candidate = match manager.register_candidate(&stream) {
                    Ok(Some(candidate)) => candidate,
                    Ok(None) => {
                        let _ = stream.shutdown(Shutdown::Both);
                        continue;
                    }
                    Err(error) => {
                        eprintln!("connection registration failed: {error}");
                        continue;
                    }
                };
                let jobs = Arc::clone(&jobs);
                let psk = Arc::clone(&psk);
                handlers.push(thread::spawn(move || {
                    if let Err(error) = handle_registered_connection(
                        stream,
                        candidate,
                        max_transfer_bytes,
                        &jobs,
                        &psk,
                    ) {
                        eprintln!("connection closed: {error}");
                    }
                }));
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                reap_finished_handlers(&mut handlers);
                thread::sleep(ACCEPT_POLL_INTERVAL);
            }
            Err(error) => {
                eprintln!("accept failed: {error}");
                thread::sleep(ACCEPT_POLL_INTERVAL);
            }
        }
    }
}

fn reap_finished_handlers(handlers: &mut Vec<JoinHandle<()>>) {
    let mut index = 0;
    while index < handlers.len() {
        if handlers[index].is_finished() {
            let handler = handlers.swap_remove(index);
            let _ = handler.join();
        } else {
            index += 1;
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct _Unused {}

enum TransferError {
    Agent(AgentError),
    Protocol(ProtocolError),
}

impl From<AgentError> for TransferError {
    fn from(value: AgentError) -> Self {
        Self::Agent(value)
    }
}

impl From<ProtocolError> for TransferError {
    fn from(value: ProtocolError) -> Self {
        Self::Protocol(value)
    }
}

fn handle_registered_connection(
    stream: TcpStream,
    candidate: CandidateConnection,
    max_transfer_bytes: u64,
    jobs: &JobManager,
    psk: &[u8],
) -> Result<(), ServiceError> {
    let peer = stream
        .peer_addr()
        .map(|address| address.to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    let session = Session::accept(
        stream,
        psk,
        SessionOptions::agent(),
        DEFAULT_MAX_CONTROL_BYTES,
    )?;
    match candidate.claim() {
        ClaimOutcome::Active(lease) => {
            handle_session(session, peer, max_transfer_bytes, jobs, Some(&lease))
        }
        ClaimOutcome::Busy(candidate) => reject_busy_candidate(session, candidate),
        ClaimOutcome::Unavailable => Ok(()),
    }
}

fn reject_busy_candidate(
    mut session: Session,
    _candidate: CandidateConnection,
) -> Result<(), ServiceError> {
    let frame = session.receive_with_idle_timeout(Some(DEFAULT_HANDSHAKE_TIMEOUT))?;
    if frame.kind != FrameType::Request {
        return Err(format!("expected request, received {:?}", frame.kind).into());
    }
    session.send_json(
        FrameType::Error,
        frame.request_id,
        &RemoteError {
            kind: "manager_busy".to_string(),
            message: "another authenticated proxy is executing a request; retry later".to_string(),
        },
    )?;
    Ok(())
}

fn handle_session(
    mut session: Session,
    peer: String,
    max_transfer_bytes: u64,
    jobs: &JobManager,
    lease: Option<&ManagementLease>,
) -> Result<(), ServiceError> {
    loop {
        let frame = match session.receive() {
            Ok(frame) => frame,
            Err(ProtocolError::Io(error)) if is_quiet_disconnect(&error) => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        if frame.kind != FrameType::Request {
            return Err(format!("expected request, received {:?}", frame.kind).into());
        }
        let _request_guard = if let Some(lease) = lease {
            match lease.begin_request() {
                Some(guard) => Some(guard),
                None => return Ok(()),
            }
        } else {
            None
        };
        let request: RemoteRequest = serde_json::from_slice(&frame.payload)?;
        if request.operation == INTERNAL_PING_OPERATION {
            session.send_json(
                FrameType::Response,
                frame.request_id,
                &RemoteResponse::success(info::agent_info(max_transfer_bytes)),
            )?;
            continue;
        }
        let started_at = Instant::now();
        log_operation_started(&peer, frame.request_id, &request.operation);
        match request.operation.as_str() {
            "upload_file" => {
                let args: UploadRequest = match serde_json::from_value(request.arguments) {
                    Ok(args) => args,
                    Err(error) => {
                        log_operation_finished(
                            &peer,
                            frame.request_id,
                            &request.operation,
                            started_at,
                            Some(&error.to_string()),
                        );
                        session.send_json(
                            FrameType::Error,
                            frame.request_id,
                            &RemoteError {
                                kind: "invalid_params".to_string(),
                                message: error.to_string(),
                            },
                        )?;
                        continue;
                    }
                };
                let result =
                    receive_upload(&mut session, frame.request_id, args, max_transfer_bytes);
                complete_transfer(
                    &mut session,
                    &peer,
                    frame.request_id,
                    &request.operation,
                    started_at,
                    result,
                )?;
            }
            "download_file" => {
                let args: DownloadRequest = match serde_json::from_value(request.arguments) {
                    Ok(args) => args,
                    Err(error) => {
                        log_operation_finished(
                            &peer,
                            frame.request_id,
                            &request.operation,
                            started_at,
                            Some(&error.to_string()),
                        );
                        session.send_json(
                            FrameType::Error,
                            frame.request_id,
                            &RemoteError {
                                kind: "invalid_params".to_string(),
                                message: error.to_string(),
                            },
                        )?;
                        continue;
                    }
                };
                let result =
                    send_download(&mut session, frame.request_id, args, max_transfer_bytes);
                complete_transfer(
                    &mut session,
                    &peer,
                    frame.request_id,
                    &request.operation,
                    started_at,
                    result,
                )?;
            }
            _ => {
                let response = match dispatch(
                    &request.operation,
                    request.arguments,
                    jobs,
                    max_transfer_bytes,
                ) {
                    Ok(value) => {
                        log_operation_finished(
                            &peer,
                            frame.request_id,
                            &request.operation,
                            started_at,
                            None,
                        );
                        RemoteResponse::success(value)
                    }
                    Err(error) => {
                        log_operation_finished(
                            &peer,
                            frame.request_id,
                            &request.operation,
                            started_at,
                            Some(&error.to_string()),
                        );
                        RemoteResponse::failure(error.into())
                    }
                };
                send_tool_response(&mut session, frame.request_id, &response)?;
            }
        }
    }
}

/// Bounded response send: a result that exceeds the control limit becomes a
/// clear `response_too_large` error instead of a protocol failure that would
/// drop the connection and leave the caller without any outcome.
fn send_tool_response(
    session: &mut Session,
    request_id: u64,
    response: &RemoteResponse,
) -> Result<(), ProtocolError> {
    let payload = match remote_android_protocol::encoding::to_vec_bounded(
        response,
        DEFAULT_MAX_CONTROL_BYTES,
    ) {
        Ok(payload) => payload,
        Err(remote_android_protocol::encoding::JsonEncodeError::Json(error)) => {
            return Err(ProtocolError::Json(error));
        }
        Err(remote_android_protocol::encoding::JsonEncodeError::TooLarge(_)) => {
            let fallback = RemoteResponse::failure(RemoteError {
                kind: "response_too_large".into(),
                message: "operation finished but its encoded response exceeded 2 MiB; reduce requested output; a command may already have run, so do not replay it based on this error".into(),
            });
            remote_android_protocol::encoding::to_vec_bounded(&fallback, DEFAULT_MAX_CONTROL_BYTES)
                .expect("bounded static error")
        }
    };
    session.send(FrameType::Response, request_id, &payload)
}

fn complete_transfer(
    session: &mut Session,
    peer: &str,
    request_id: u64,
    operation: &str,
    started_at: Instant,
    result: Result<(), TransferError>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    match result {
        Ok(()) => {
            log_operation_finished(peer, request_id, operation, started_at, None);
            Ok(())
        }
        Err(TransferError::Agent(error)) => {
            log_operation_finished(
                peer,
                request_id,
                operation,
                started_at,
                Some(&error.to_string()),
            );
            session.send_json(FrameType::Error, request_id, &RemoteError::from(error))?;
            Ok(())
        }
        Err(TransferError::Protocol(error)) => {
            log_operation_finished(
                peer,
                request_id,
                operation,
                started_at,
                Some(&error.to_string()),
            );
            Err(error.into())
        }
    }
}

fn log_operation_started(peer: &str, request_id: u64, operation: &str) {
    eprintln!(
        "[operation] peer={peer} request_id={request_id} operation={operation} status=started"
    );
}

fn log_operation_finished(
    peer: &str,
    request_id: u64,
    operation: &str,
    started_at: Instant,
    error: Option<&str>,
) {
    let elapsed_ms = started_at.elapsed().as_millis();
    match error {
        Some(error) => eprintln!(
            "[operation] peer={peer} request_id={request_id} operation={operation} status=failed elapsed_ms={elapsed_ms} error={error}"
        ),
        None => eprintln!(
            "[operation] peer={peer} request_id={request_id} operation={operation} status=succeeded elapsed_ms={elapsed_ms}"
        ),
    }
}

fn is_quiet_disconnect(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::UnexpectedEof
            | std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::WouldBlock
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::BrokenPipe
            | std::io::ErrorKind::NotConnected
    )
}

fn receive_upload(
    session: &mut Session,
    request_id: u64,
    args: UploadRequest,
    max_bytes: u64,
) -> Result<(), TransferError> {
    if args.size > max_bytes {
        return Err(
            AgentError::invalid(format!("file exceeds transfer limit ({max_bytes})")).into(),
        );
    }
    validate_sha256(&args.sha256)?;
    if args
        .mode
        .is_some_and(|mode| mode > remote_android_protocol::MAX_UNIX_MODE)
    {
        return Err(AgentError::invalid("mode must be in range 0..=4095").into());
    }
    let target = normalized_path(&args.remote_path)?;
    if let Ok(metadata) = std::fs::symlink_metadata(&target) {
        if !metadata.file_type().is_file() {
            return Err(AgentError::invalid(
                "destination must be a regular file and not a symlink",
            )
            .into());
        }
        if !args.overwrite {
            return Err(AgentError::invalid(format!(
                "destination already exists: {}",
                target.display()
            ))
            .into());
        }
    }
    let partial = upload_partial_path(&target, &args.sha256)?;
    let mut file = open_upload_partial(&partial, args.resume)?;
    let mut cleanup = UploadPartialCleanup::new(partial.clone(), args.resume);
    let mut offset = file
        .metadata()
        .map_err(|error| AgentError::io("stat upload partial file", error))?
        .len();
    if offset > args.size {
        file.set_len(0)
            .map_err(|error| AgentError::io("truncate upload partial file", error))?;
        offset = 0;
    }
    let (mut digest, prefix_sha256) = hash_prefix(&mut file, offset)?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|error| AgentError::io("seek upload partial file", error))?;
    session.send_json(
        FrameType::Response,
        request_id,
        &TransferMetadata {
            size: args.size,
            offset,
            prefix_sha256: (offset > 0).then_some(prefix_sha256),
        },
    )?;
    let mut total = offset;
    loop {
        let frame = session.receive_with_idle_timeout(Some(DEFAULT_TRANSFER_IDLE_TIMEOUT))?;
        if frame.request_id != request_id {
            return Err(AgentError::command("request id changed during upload").into());
        }
        match frame.kind {
            FrameType::Chunk => {
                total = total
                    .checked_add(frame.payload.len() as u64)
                    .ok_or_else(|| AgentError::invalid("transfer size overflow"))?;
                if total > args.size || total > max_bytes {
                    return Err(AgentError::invalid("upload exceeded declared size").into());
                }
                file.write_all(&frame.payload)
                    .map_err(|error| AgentError::io("write upload temporary file", error))?;
                digest.update(&frame.payload);
            }
            FrameType::End => {
                let end: TransferEnd = serde_json::from_slice(&frame.payload)
                    .map_err(|error| AgentError::invalid(error.to_string()))?;
                let actual = hex_lower(digest.finalize());
                if total != args.size
                    || end.size != total
                    || !end.sha256.eq_ignore_ascii_case(&actual)
                    || !args.sha256.eq_ignore_ascii_case(&actual)
                {
                    return Err(AgentError::invalid("upload length or SHA-256 mismatch").into());
                }
                file.flush()
                    .and_then(|_| file.sync_all())
                    .map_err(|error| AgentError::io("flush upload temporary file", error))?;
                if args.mode.is_some() {
                    set_optional_mode(&partial, args.mode)?;
                } else {
                    preserve_existing_mode(&target, &partial)?;
                }
                drop(file);
                persist_path_replace(&partial, &target, args.overwrite)?;
                cleanup.committed = true;
                let response = RemoteResponse::success(json!({
                    "bytes_transferred": total - offset,
                    "size": total,
                    "resumed_from": offset,
                    "sha256": actual,
                    "mode": args.mode
                }));
                session
                    .send_json(FrameType::Response, request_id, &response)
                    .map_err(TransferError::from)?;
                return Ok(());
            }
            _ => return Err(AgentError::command("unexpected frame during upload").into()),
        }
    }
}

struct UploadPartialCleanup {
    path: PathBuf,
    keep_on_failure: bool,
    committed: bool,
}

impl UploadPartialCleanup {
    fn new(path: PathBuf, keep_on_failure: bool) -> Self {
        Self {
            path,
            keep_on_failure,
            committed: false,
        }
    }
}

impl Drop for UploadPartialCleanup {
    fn drop(&mut self) {
        if !self.keep_on_failure && !self.committed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn send_download(
    session: &mut Session,
    request_id: u64,
    args: DownloadRequest,
    max_bytes: u64,
) -> Result<(), TransferError> {
    let path = normalized_path(&args.remote_path)?;
    let (mut file, size) = ensure_regular_file(&path)?;
    if size > max_bytes {
        return Err(
            AgentError::invalid(format!("file exceeds transfer limit ({max_bytes})")).into(),
        );
    }
    if args.offset > max_bytes {
        return Err(AgentError::invalid("download offset exceeds transfer limit").into());
    }
    if let Some(prefix) = &args.prefix_sha256 {
        validate_sha256(prefix)?;
    }
    let requested_offset = args.offset.min(size);
    let (prefix_digest, prefix_sha256) = hash_prefix(&mut file, requested_offset)?;
    let accepted_offset = if requested_offset == args.offset
        && (args.offset == 0
            || args
                .prefix_sha256
                .as_deref()
                .is_some_and(|expected| expected.eq_ignore_ascii_case(&prefix_sha256)))
    {
        args.offset
    } else {
        0
    };
    let mut digest = if accepted_offset == requested_offset {
        prefix_digest
    } else {
        Sha256::new()
    };
    file.seek(SeekFrom::Start(accepted_offset))
        .map_err(|error| AgentError::io(format!("seek {}", path.display()), error))?;
    session.send_json(
        FrameType::Response,
        request_id,
        &TransferMetadata {
            size,
            offset: accepted_offset,
            prefix_sha256: (accepted_offset > 0).then_some(prefix_sha256),
        },
    )?;
    let mut total = accepted_offset;
    let mut buffer = vec![0u8; DEFAULT_CHUNK_BYTES];
    loop {
        let read = file.read(&mut buffer).map_err(|error| {
            AgentError::io(
                format!("read {}", Path::new(&args.remote_path).display()),
                error,
            )
        })?;
        if read == 0 {
            break;
        }
        session.send(FrameType::Chunk, request_id, &buffer[..read])?;
        digest.update(&buffer[..read]);
        total += read as u64;
    }
    let end = TransferEnd {
        size: total,
        sha256: hex_lower(digest.finalize()),
    };
    session
        .send_json(FrameType::End, request_id, &end)
        .map_err(TransferError::from)
}

fn upload_partial_path(target: &Path, sha256: &str) -> Result<PathBuf, AgentError> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| AgentError::invalid("remote_path must name a UTF-8 file"))?;
    Ok(parent.join(format!(
        ".remoteandroid-upload-{name}-{}.part",
        &sha256[..16]
    )))
}

fn open_upload_partial(path: &Path, resume: bool) -> Result<File, AgentError> {
    if let Ok(metadata) = fs::symlink_metadata(path) {
        if !metadata.file_type().is_file() {
            return Err(AgentError::invalid(
                "upload partial path is not a regular file",
            ));
        }
        if !resume {
            fs::remove_file(path).map_err(|error| {
                AgentError::io(
                    format!("remove stale upload partial {}", path.display()),
                    error,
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
        .map_err(|error| AgentError::io(format!("open upload partial {}", path.display()), error))
}

fn hash_prefix(file: &mut File, length: u64) -> Result<(Sha256, String), AgentError> {
    file.seek(SeekFrom::Start(0))
        .map_err(|error| AgentError::io("seek transfer file", error))?;
    let mut digest = Sha256::new();
    let mut remaining = length;
    let mut buffer = [0u8; 64 * 1024];
    while remaining > 0 {
        let limit = buffer.len().min(remaining as usize);
        let read = file
            .read(&mut buffer[..limit])
            .map_err(|error| AgentError::io("read transfer prefix", error))?;
        if read == 0 {
            return Err(AgentError::invalid(
                "transfer prefix is shorter than declared",
            ));
        }
        digest.update(&buffer[..read]);
        remaining -= read as u64;
    }
    let prefix = hex_lower(digest.clone().finalize());
    Ok((digest, prefix))
}

fn validate_sha256(value: &str) -> Result<(), AgentError> {
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err(AgentError::invalid(
            "SHA-256 must contain exactly 64 hexadecimal characters",
        ))
    }
}
