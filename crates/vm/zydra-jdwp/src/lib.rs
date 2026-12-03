//! Async JDWP (Java Debug Wire Protocol) TCP server for Zydra's clean-room DEX VM.
//!
//! Implements the `"JDWP-Handshake"` wire handshake, 11-byte big-endian binary packet framing,
//! and core command sets (`VirtualMachine`, `ThreadReference`, `EventRequest`, `StackFrame`),
//! backed by a shared [`DebugSessionState`] that `zydra-interp` queries at safepoints.

pub mod protocol;
pub mod state;

use crate::protocol::{
    cmd_set, error_code, event_req_cmd, read_command_packet, stack_frame_cmd, thread_cmd, vm_cmd,
    write_reply_packet, JdwpCommandPacket, JdwpReader, JdwpReplyPacket, JdwpWriter,
    JDWP_HANDSHAKE, JDWP_ID_SIZE,
};
use crate::state::{DebugLocation, DebugSessionState, EventModifier};
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{debug, trace, warn};
use zydra_abi::DexValue;
use zydra_types::{ZydraError, ZydraResult};

pub const JDWP_MAJOR: i32 = 1;
pub const JDWP_MINOR: i32 = 8;
pub const VM_NAME: &str = "ZydraVM";
pub const VM_VERSION: &str = "0.1.0";
pub const VM_DESCRIPTION: &str = "Zydra Clean-Room Android 14 DEX VM (JDWP 1.8)";

/// Async JDWP TCP server listening for debugger attachments (Android Studio / jdb / custom clients).
pub struct JdwpServer {
    listener: TcpListener,
    local_addr: SocketAddr,
    state: Arc<DebugSessionState>,
}

/// Handle to a running background [`JdwpServer`] task.
pub struct JdwpServerHandle {
    pub local_addr: SocketAddr,
    shutdown_tx: watch::Sender<bool>,
    task: JoinHandle<()>,
}

impl JdwpServerHandle {
    pub fn port(&self) -> u16 {
        self.local_addr.port()
    }

    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        let _ = self.task.await;
    }
}

impl JdwpServer {
    /// Bind a JDWP TCP listener to `bind_addr` (e.g. `"127.0.0.1:8700"` or `"127.0.0.1:0"`).
    pub async fn bind(bind_addr: &str, state: Arc<DebugSessionState>) -> ZydraResult<Self> {
        let listener = TcpListener::bind(bind_addr).await?;
        let local_addr = listener.local_addr()?;
        debug!(addr = %local_addr, "JDWP server bound");
        Ok(Self {
            listener,
            local_addr,
            state,
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn port(&self) -> u16 {
        self.local_addr.port()
    }

    pub fn state(&self) -> &Arc<DebugSessionState> {
        &self.state
    }

    /// Spawn the JDWP accept loop onto the current Tokio runtime.
    pub fn spawn(self) -> JdwpServerHandle {
        let local_addr = self.local_addr;
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
        let state = self.state;
        let listener = self.listener;

        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = shutdown_rx.changed() => {
                        if *shutdown_rx.borrow() {
                            debug!(addr = %local_addr, "JDWP server shutting down");
                            break;
                        }
                    }
                    accepted = listener.accept() => {
                        match accepted {
                            Ok((stream, peer)) => {
                                debug!(%peer, "JDWP client connected");
                                let conn_state = Arc::clone(&state);
                                tokio::spawn(async move {
                                    if let Err(err) = handle_connection(stream, conn_state).await {
                                        warn!(%peer, error = %err, "JDWP connection closed with error");
                                    }
                                });
                            }
                            Err(err) => {
                                warn!(error = %err, "JDWP accept error");
                            }
                        }
                    }
                }
            }
        });

        JdwpServerHandle {
            local_addr,
            shutdown_tx,
            task,
        }
    }
}

/// Handle a single JDWP TCP client connection from handshake through command loop.
pub async fn handle_connection(
    mut stream: TcpStream,
    state: Arc<DebugSessionState>,
) -> ZydraResult<()> {
    let mut handshake = [0u8; 14];
    stream.read_exact(&mut handshake).await?;
    if &handshake != JDWP_HANDSHAKE {
        return Err(ZydraError::Protocol(format!(
            "invalid JDWP handshake: {:?}",
            String::from_utf8_lossy(&handshake)
        )));
    }
    stream.write_all(JDWP_HANDSHAKE).await?;
    stream.flush().await?;
    debug!("JDWP handshake completed");

    while let Some(cmd) = read_command_packet(&mut stream).await? {
        trace!(
            id = cmd.id,
            command_set = cmd.command_set,
            command = cmd.command,
            payload_len = cmd.data.len(),
            "JDWP command received"
        );
        let reply = dispatch_command(&cmd, &state);
        write_reply_packet(&mut stream, &reply).await?;
    }

    Ok(())
}

/// Pure synchronous command dispatcher translating a [`JdwpCommandPacket`] into a [`JdwpReplyPacket`].
pub fn dispatch_command(cmd: &JdwpCommandPacket, state: &DebugSessionState) -> JdwpReplyPacket {
    match cmd.command_set {
        cmd_set::VIRTUAL_MACHINE => handle_virtual_machine(cmd, state),
        cmd_set::THREAD_REFERENCE => handle_thread_reference(cmd, state),
        cmd_set::EVENT_REQUEST => handle_event_request(cmd, state),
        cmd_set::STACK_FRAME => handle_stack_frame(cmd, state),
        _ => JdwpReplyPacket::err(cmd.id, error_code::NOT_IMPLEMENTED),
    }
}

fn handle_virtual_machine(cmd: &JdwpCommandPacket, state: &DebugSessionState) -> JdwpReplyPacket {
    match cmd.command {
        vm_cmd::VERSION => {
            let mut w = JdwpWriter::new();
            w.write_string(VM_DESCRIPTION);
            w.write_i32(JDWP_MAJOR);
            w.write_i32(JDWP_MINOR);
            w.write_string(VM_VERSION);
            w.write_string(VM_NAME);
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        vm_cmd::CLASSES_BY_SIGNATURE => {
            let mut r = JdwpReader::new(&cmd.data);
            let Ok(sig) = r.read_string() else {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            };
            let matches = state.classes_by_signature(&sig);
            let mut w = JdwpWriter::new();
            w.write_i32(matches.len() as i32);
            for cls in matches {
                w.write_u8(cls.ref_type_tag);
                w.write_u64(cls.type_id);
                w.write_i32(cls.status);
            }
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        vm_cmd::ALL_CLASSES => {
            let classes = state.all_classes();
            let mut w = JdwpWriter::new();
            w.write_i32(classes.len() as i32);
            for cls in classes {
                w.write_u8(cls.ref_type_tag);
                w.write_u64(cls.type_id);
                w.write_string(&cls.signature);
                w.write_i32(cls.status);
            }
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        vm_cmd::ALL_THREADS => {
            let threads = state.all_thread_ids();
            let mut w = JdwpWriter::new();
            w.write_i32(threads.len() as i32);
            for tid in threads {
                w.write_u64(tid);
            }
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        vm_cmd::ID_SIZES => {
            let mut w = JdwpWriter::new();
            w.write_i32(JDWP_ID_SIZE); // fieldIDSize
            w.write_i32(JDWP_ID_SIZE); // methodIDSize
            w.write_i32(JDWP_ID_SIZE); // objectIDSize
            w.write_i32(JDWP_ID_SIZE); // referenceTypeIDSize
            w.write_i32(JDWP_ID_SIZE); // frameIDSize
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        vm_cmd::SUSPEND => {
            state.suspend_vm();
            JdwpReplyPacket::ok(cmd.id, Vec::new())
        }
        vm_cmd::RESUME => {
            state.resume_vm();
            JdwpReplyPacket::ok(cmd.id, Vec::new())
        }
        vm_cmd::CAPABILITIES_NEW => {
            // JDWP CapabilitiesNew returns exactly 32 boolean bytes.
            let mut w = JdwpWriter::new();
            let mut caps = [false; 32];
            caps[2] = true; // canGetBytecodes
            caps[13] = true; // canRequestVMDeathEvent
            for cap in caps {
                w.write_bool(cap);
            }
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        _ => JdwpReplyPacket::err(cmd.id, error_code::NOT_IMPLEMENTED),
    }
}

fn handle_thread_reference(cmd: &JdwpCommandPacket, state: &DebugSessionState) -> JdwpReplyPacket {
    let mut r = JdwpReader::new(&cmd.data);
    let Ok(thread_id) = r.read_u64() else {
        return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
    };
    let Some(thread) = state.get_thread(thread_id) else {
        return JdwpReplyPacket::err(cmd.id, error_code::INVALID_THREAD);
    };

    match cmd.command {
        thread_cmd::NAME => {
            let mut w = JdwpWriter::new();
            w.write_string(&thread.name);
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        thread_cmd::STATUS => {
            let mut w = JdwpWriter::new();
            w.write_i32(thread.status);
            let suspend_status = if thread.suspend_count > 0 || state.is_suspended() {
                1 // SUSPEND_STATUS_SUSPENDED
            } else {
                0
            };
            w.write_i32(suspend_status);
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        thread_cmd::FRAMES => {
            let Ok(start_frame) = r.read_i32() else {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            };
            let Ok(length) = r.read_i32() else {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            };
            if start_frame < 0 {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            }
            let start = start_frame as usize;
            let slice = if start >= thread.frames.len() {
                &[][..]
            } else if length < 0 {
                &thread.frames[start..]
            } else {
                let end = (start + length as usize).min(thread.frames.len());
                &thread.frames[start..end]
            };

            let mut w = JdwpWriter::new();
            w.write_i32(slice.len() as i32);
            for frame in slice {
                w.write_u64(frame.frame_id);
                w.write_u8(frame.location.type_tag);
                w.write_u64(frame.location.class_id);
                w.write_u64(frame.location.method_id);
                w.write_u64(frame.location.index);
            }
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        _ => JdwpReplyPacket::err(cmd.id, error_code::NOT_IMPLEMENTED),
    }
}

fn handle_event_request(cmd: &JdwpCommandPacket, state: &DebugSessionState) -> JdwpReplyPacket {
    match cmd.command {
        event_req_cmd::SET => {
            let mut r = JdwpReader::new(&cmd.data);
            let Ok(kind) = r.read_u8() else {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            };
            let Ok(suspend_policy) = r.read_u8() else {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            };
            let Ok(mod_count) = r.read_i32() else {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            };
            if mod_count < 0 {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            }

            let mut modifiers = Vec::with_capacity(mod_count as usize);
            for _ in 0..mod_count {
                match parse_modifier(&mut r) {
                    Ok(m) => modifiers.push(m),
                    Err(_) => return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT),
                }
            }

            let request_id = state.add_event_request(kind, suspend_policy, modifiers);
            let mut w = JdwpWriter::new();
            w.write_i32(request_id);
            JdwpReplyPacket::ok(cmd.id, w.finish())
        }
        event_req_cmd::CLEAR => {
            let mut r = JdwpReader::new(&cmd.data);
            let Ok(kind) = r.read_u8() else {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            };
            let Ok(request_id) = r.read_i32() else {
                return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
            };
            if state.clear_event_request(kind, request_id) {
                JdwpReplyPacket::ok(cmd.id, Vec::new())
            } else {
                JdwpReplyPacket::err(cmd.id, error_code::NOT_FOUND)
            }
        }
        event_req_cmd::CLEAR_ALL_BREAKPOINTS => {
            state.clear_all_breakpoints();
            JdwpReplyPacket::ok(cmd.id, Vec::new())
        }
        _ => JdwpReplyPacket::err(cmd.id, error_code::NOT_IMPLEMENTED),
    }
}

fn parse_modifier(r: &mut JdwpReader<'_>) -> ZydraResult<EventModifier> {
    let mod_kind = r.read_u8()?;
    match mod_kind {
        1 => Ok(EventModifier::Count(r.read_i32()?)),
        3 => Ok(EventModifier::ThreadOnly(r.read_u64()?)),
        4 => Ok(EventModifier::ClassOnly(r.read_u64()?)),
        5 => Ok(EventModifier::ClassMatch(r.read_string()?)),
        6 => Ok(EventModifier::ClassExclude(r.read_string()?)),
        7 => {
            let type_tag = r.read_u8()?;
            let class_id = r.read_u64()?;
            let method_id = r.read_u64()?;
            let index = r.read_u64()?;
            Ok(EventModifier::LocationOnly(DebugLocation {
                type_tag,
                class_id,
                method_id,
                index,
            }))
        }
        8 => {
            let ref_type_id = r.read_u64()?;
            let caught = r.read_u8()? != 0;
            let uncaught = r.read_u8()? != 0;
            Ok(EventModifier::ExceptionOnly {
                ref_type_id,
                caught,
                uncaught,
            })
        }
        9 => {
            let declaring_class_id = r.read_u64()?;
            let field_id = r.read_u64()?;
            Ok(EventModifier::FieldOnly {
                declaring_class_id,
                field_id,
            })
        }
        10 => {
            let thread_id = r.read_u64()?;
            let size = r.read_i32()?;
            let depth = r.read_i32()?;
            Ok(EventModifier::Step {
                thread_id,
                size,
                depth,
            })
        }
        11 => Ok(EventModifier::InstanceOnly(r.read_u64()?)),
        12 => Ok(EventModifier::SourceNameMatch(r.read_string()?)),
        other => Err(ZydraError::Protocol(format!(
            "unsupported EventRequest modifier kind {other}"
        ))),
    }
}

fn handle_stack_frame(cmd: &JdwpCommandPacket, state: &DebugSessionState) -> JdwpReplyPacket {
    if cmd.command != stack_frame_cmd::GET_VALUES {
        return JdwpReplyPacket::err(cmd.id, error_code::NOT_IMPLEMENTED);
    }
    let mut r = JdwpReader::new(&cmd.data);
    let Ok(thread_id) = r.read_u64() else {
        return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
    };
    let Ok(frame_id) = r.read_u64() else {
        return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
    };
    let Ok(slot_count) = r.read_i32() else {
        return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
    };
    if slot_count < 0 {
        return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
    }

    let Some(thread) = state.get_thread(thread_id) else {
        return JdwpReplyPacket::err(cmd.id, error_code::INVALID_THREAD);
    };
    let Some(frame) = thread.frames.iter().find(|f| f.frame_id == frame_id) else {
        return JdwpReplyPacket::err(cmd.id, error_code::INVALID_FRAMEID);
    };

    let mut requested = Vec::with_capacity(slot_count as usize);
    for _ in 0..slot_count {
        let Ok(slot) = r.read_i32() else {
            return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
        };
        let Ok(sigbyte) = r.read_u8() else {
            return JdwpReplyPacket::err(cmd.id, error_code::ILLEGAL_ARGUMENT);
        };
        requested.push((slot, sigbyte));
    }

    let mut w = JdwpWriter::new();
    w.write_i32(requested.len() as i32);
    for (slot, _sigbyte) in requested {
        let val = frame.locals.get(&slot).unwrap_or(&DexValue::Int(0));
        w.write_tagged_value(val);
    }
    JdwpReplyPacket::ok(cmd.id, w.finish())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{event_kind, read_reply_packet, type_tag};
    use crate::state::DebugStackFrame;
    use std::collections::BTreeMap;

    async fn send_cmd(
        stream: &mut TcpStream,
        id: u32,
        command_set: u8,
        command: u8,
        data: Vec<u8>,
    ) -> JdwpReplyPacket {
        let pkt = JdwpCommandPacket {
            id,
            flags: 0,
            command_set,
            command,
            data,
        };
        stream.write_all(&pkt.encode()).await.unwrap();
        stream.flush().await.unwrap();
        read_reply_packet(stream).await.unwrap()
    }

    #[tokio::test]
    async fn tcp_jdwp_handshake_vm_queries_and_breakpoints_roundtrip() {
        let state = Arc::new(DebugSessionState::new());
        let main_cls_id = state.register_class("Lcom/example/MainActivity;");
        let mut locals = BTreeMap::new();
        locals.insert(0, DexValue::Int(42));
        locals.insert(1, DexValue::Bool(true));
        state.update_thread_frames(
            1,
            vec![DebugStackFrame {
                frame_id: 9001,
                location: DebugLocation {
                    type_tag: type_tag::CLASS,
                    class_id: main_cls_id,
                    method_id: 77,
                    index: 12,
                },
                locals,
            }],
        );

        let server = JdwpServer::bind("127.0.0.1:0", Arc::clone(&state))
            .await
            .unwrap();
        let addr = server.local_addr();
        let handle = server.spawn();

        let mut client = TcpStream::connect(addr).await.unwrap();

        // 1. JDWP-Handshake
        client.write_all(JDWP_HANDSHAKE).await.unwrap();
        let mut hs_reply = [0u8; 14];
        client.read_exact(&mut hs_reply).await.unwrap();
        assert_eq!(&hs_reply, JDWP_HANDSHAKE);

        // 2. VirtualMachine.Version (1, 1)
        let reply = send_cmd(&mut client, 1, cmd_set::VIRTUAL_MACHINE, vm_cmd::VERSION, vec![]).await;
        assert_eq!(reply.id, 1);
        assert_eq!(reply.error_code, error_code::NONE);
        let mut r = JdwpReader::new(&reply.data);
        let desc = r.read_string().unwrap();
        let major = r.read_i32().unwrap();
        let minor = r.read_i32().unwrap();
        let vm_ver = r.read_string().unwrap();
        let vm_name = r.read_string().unwrap();
        assert!(desc.contains("Zydra"));
        assert_eq!((major, minor), (1, 8));
        assert_eq!(vm_ver, "0.1.0");
        assert_eq!(vm_name, "ZydraVM");

        // 3. VirtualMachine.IDSizes (1, 7)
        let reply = send_cmd(&mut client, 2, cmd_set::VIRTUAL_MACHINE, vm_cmd::ID_SIZES, vec![]).await;
        assert_eq!(reply.error_code, error_code::NONE);
        let mut r = JdwpReader::new(&reply.data);
        for _ in 0..5 {
            assert_eq!(r.read_i32().unwrap(), 8);
        }

        // 4. VirtualMachine.ClassesBySignature (1, 2) & AllClasses (1, 3)
        let mut w = JdwpWriter::new();
        w.write_string("Lcom/example/MainActivity;");
        let reply = send_cmd(
            &mut client,
            3,
            cmd_set::VIRTUAL_MACHINE,
            vm_cmd::CLASSES_BY_SIGNATURE,
            w.finish(),
        )
        .await;
        let mut r = JdwpReader::new(&reply.data);
        assert_eq!(r.read_i32().unwrap(), 1);
        assert_eq!(r.read_u8().unwrap(), type_tag::CLASS);
        assert_eq!(r.read_u64().unwrap(), main_cls_id);

        // 5. VirtualMachine.CapabilitiesNew (1, 17)
        let reply = send_cmd(
            &mut client,
            4,
            cmd_set::VIRTUAL_MACHINE,
            vm_cmd::CAPABILITIES_NEW,
            vec![],
        )
        .await;
        assert_eq!(reply.data.len(), 32);

        // 6. VirtualMachine.Suspend (1, 8) & ThreadReference.Status (11, 4) & Resume (1, 9)
        assert!(!state.is_suspended());
        let reply = send_cmd(&mut client, 5, cmd_set::VIRTUAL_MACHINE, vm_cmd::SUSPEND, vec![]).await;
        assert_eq!(reply.error_code, error_code::NONE);
        assert!(state.is_suspended());

        let mut w = JdwpWriter::new();
        w.write_u64(1);
        let reply = send_cmd(&mut client, 6, cmd_set::THREAD_REFERENCE, thread_cmd::STATUS, w.finish()).await;
        let mut r = JdwpReader::new(&reply.data);
        assert_eq!(r.read_i32().unwrap(), state::THREAD_STATUS_RUNNING);
        assert_eq!(r.read_i32().unwrap(), 1); // suspended

        // ThreadReference.Name (11, 1)
        let mut w = JdwpWriter::new();
        w.write_u64(1);
        let reply = send_cmd(&mut client, 7, cmd_set::THREAD_REFERENCE, thread_cmd::NAME, w.finish()).await;
        let mut r = JdwpReader::new(&reply.data);
        assert_eq!(r.read_string().unwrap(), "main");

        // ThreadReference.Frames (11, 6) & StackFrame.GetValues (16, 1)
        let mut w = JdwpWriter::new();
        w.write_u64(1);
        w.write_i32(0);
        w.write_i32(-1);
        let reply = send_cmd(&mut client, 8, cmd_set::THREAD_REFERENCE, thread_cmd::FRAMES, w.finish()).await;
        let mut r = JdwpReader::new(&reply.data);
        assert_eq!(r.read_i32().unwrap(), 1);
        let frame_id = r.read_u64().unwrap();
        assert_eq!(frame_id, 9001);

        let mut w = JdwpWriter::new();
        w.write_u64(1);
        w.write_u64(frame_id);
        w.write_i32(2);
        w.write_i32(0);
        w.write_u8(b'I');
        w.write_i32(1);
        w.write_u8(b'Z');
        let reply = send_cmd(
            &mut client,
            9,
            cmd_set::STACK_FRAME,
            stack_frame_cmd::GET_VALUES,
            w.finish(),
        )
        .await;
        let mut r = JdwpReader::new(&reply.data);
        assert_eq!(r.read_i32().unwrap(), 2);
        assert_eq!(r.read_u8().unwrap(), b'I');
        assert_eq!(r.read_i32().unwrap(), 42);
        assert_eq!(r.read_u8().unwrap(), b'Z');
        assert_eq!(r.read_u8().unwrap(), 1);

        // Resume VM
        let reply = send_cmd(&mut client, 10, cmd_set::VIRTUAL_MACHINE, vm_cmd::RESUME, vec![]).await;
        assert_eq!(reply.error_code, error_code::NONE);
        assert!(!state.is_suspended());

        // 7. EventRequest.Set (15, 1) Breakpoint with LocationOnly modifier -> verify safepoint hit -> Clear (15, 2)
        let mut w = JdwpWriter::new();
        w.write_u8(event_kind::BREAKPOINT);
        w.write_u8(2); // SUSPEND_ALL
        w.write_i32(1); // 1 modifier
        w.write_u8(7); // LocationOnly
        w.write_u8(type_tag::CLASS);
        w.write_u64(main_cls_id);
        w.write_u64(77);
        w.write_u64(12);
        let reply = send_cmd(
            &mut client,
            11,
            cmd_set::EVENT_REQUEST,
            event_req_cmd::SET,
            w.finish(),
        )
        .await;
        assert_eq!(reply.error_code, error_code::NONE);
        let mut r = JdwpReader::new(&reply.data);
        let bp_req_id = r.read_i32().unwrap();
        assert_eq!(state.should_break(main_cls_id, 77, 12), Some(bp_req_id));
        assert_eq!(state.should_break(main_cls_id, 77, 14), None);

        // EventRequest.Set MethodEntry with ClassMatch modifier
        let mut w = JdwpWriter::new();
        w.write_u8(event_kind::METHOD_ENTRY);
        w.write_u8(0); // SUSPEND_NONE
        w.write_i32(1);
        w.write_u8(5); // ClassMatch
        w.write_string("Lcom/example/*");
        let reply = send_cmd(
            &mut client,
            12,
            cmd_set::EVENT_REQUEST,
            event_req_cmd::SET,
            w.finish(),
        )
        .await;
        let me_req_id = JdwpReader::new(&reply.data).read_i32().unwrap();
        assert_eq!(
            state.matches_method_entry("Lcom/example/MainActivity;"),
            Some(me_req_id)
        );

        // Clear breakpoint via EventRequest.Clear (15, 2)
        let mut w = JdwpWriter::new();
        w.write_u8(event_kind::BREAKPOINT);
        w.write_i32(bp_req_id);
        let reply = send_cmd(
            &mut client,
            13,
            cmd_set::EVENT_REQUEST,
            event_req_cmd::CLEAR,
            w.finish(),
        )
        .await;
        assert_eq!(reply.error_code, error_code::NONE);
        assert_eq!(state.should_break(main_cls_id, 77, 12), None);

        drop(client);
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn jdwp_rejects_bad_handshake_and_handles_all_classes_and_clear_all() {
        let state = Arc::new(DebugSessionState::new());
        let cls_a = state.register_class("Lcom/example/A;");
        let _cls_b = state.register_class("Lcom/example/B;");
        let worker_tid = state.register_thread("worker-1");

        let server = JdwpServer::bind("127.0.0.1:0", Arc::clone(&state))
            .await
            .unwrap();
        let addr = server.local_addr();
        let handle = server.spawn();

        // Bad handshake closes cleanly without crashing server.
        {
            let mut bad = TcpStream::connect(addr).await.unwrap();
            bad.write_all(b"NOT-A-JDWP-HS!").await.unwrap();
            let mut buf = [0u8; 14];
            let read_res = bad.read(&mut buf).await.unwrap();
            assert_eq!(read_res, 0);
        }

        // Subsequent valid client succeeds.
        let mut client = TcpStream::connect(addr).await.unwrap();
        client.write_all(JDWP_HANDSHAKE).await.unwrap();
        let mut hs = [0u8; 14];
        client.read_exact(&mut hs).await.unwrap();
        assert_eq!(&hs, JDWP_HANDSHAKE);

        // AllClasses (1, 3)
        let reply = send_cmd(&mut client, 1, cmd_set::VIRTUAL_MACHINE, vm_cmd::ALL_CLASSES, vec![]).await;
        assert_eq!(reply.error_code, error_code::NONE);
        let mut r = JdwpReader::new(&reply.data);
        assert_eq!(r.read_i32().unwrap(), 2);

        // AllThreads (1, 4)
        let reply = send_cmd(&mut client, 2, cmd_set::VIRTUAL_MACHINE, vm_cmd::ALL_THREADS, vec![]).await;
        let mut r = JdwpReader::new(&reply.data);
        assert_eq!(r.read_i32().unwrap(), 2);
        let t1 = r.read_u64().unwrap();
        let t2 = r.read_u64().unwrap();
        assert!(t1 == 1 && t2 == worker_tid);

        // Set breakpoint then ClearAllBreakpoints (15, 3)
        let mut w = JdwpWriter::new();
        w.write_u8(event_kind::BREAKPOINT);
        w.write_u8(2);
        w.write_i32(1);
        w.write_u8(7);
        w.write_u8(type_tag::CLASS);
        w.write_u64(cls_a);
        w.write_u64(5);
        w.write_u64(0);
        let _ = send_cmd(&mut client, 3, cmd_set::EVENT_REQUEST, event_req_cmd::SET, w.finish()).await;
        assert!(state.should_break(cls_a, 5, 0).is_some());

        let reply = send_cmd(
            &mut client,
            4,
            cmd_set::EVENT_REQUEST,
            event_req_cmd::CLEAR_ALL_BREAKPOINTS,
            vec![],
        )
        .await;
        assert_eq!(reply.error_code, error_code::NONE);
        assert!(state.should_break(cls_a, 5, 0).is_none());

        // Unknown command set returns NOT_IMPLEMENTED
        let reply = send_cmd(&mut client, 5, 250, 1, vec![]).await;
        assert_eq!(reply.error_code, error_code::NOT_IMPLEMENTED);

        drop(client);
        handle.shutdown().await;
    }
}
