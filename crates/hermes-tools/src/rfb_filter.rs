//! Byte-level RFB client→server gate for the Bot Desktop WebSocket bridge.
//!
//! PARITY: `bots/desktop/rfb_filter.py` @ a6d60ed (34-LOC shim at
//! `tools/bot_desktop/rfb_filter.py` forwards to it; 108 LOC real module).
//!
//! noVNC `viewOnly` is a UI hint; the bridge parses the client stream and
//! forwards only non-input messages from viewers that do not hold the lease.
//! Messages do not align with WebSocket frames, so this is a stateful stream
//! parser fed arbitrary chunks (RFC 6143 §7.5 layouts; TigerVNC
//! EnableContinuousUpdates 150, Fence 248 and SetDesktopSize 251 are framed
//! too. 150 and 248 pass through untouched since they carry no input; QEMU
//! Extended KeyEvent 255 is keyboard input and is gated like KeyEvent;
//! SetDesktopSize resizes the bot framebuffer under the agent so it is gated
//! like input: only the lease holder may send it).
//!
//! Xvnc runs `-SecurityTypes None`, so the handshake is fixed-size: 12-byte
//! version, 1-byte security choice, then `ClientInit` (1 byte). `ServerInit`
//! is server→client and never crosses this filter.
//!
//! DIVERGENCE: upstream raises `ValueError`; here `feed` and framing return
//! `Result<_, RfbFilterError>` with the same message text. No other behavior
//! differs.

use std::fmt;

/// Client-declared `ClientCutText` payload cap (TigerVNC default `MaxCutText`,
/// kept in sync with `launcher.sh -MaxCutText`). The length is client-declared
/// (int32); without a cap a ticketed viewer with no lease could make the
/// bridge buffer ~2 GiB waiting for a payload.
///
/// PARITY: `_MAX_CUT_TEXT = 256 * 1024`.
pub const MAX_CUT_TEXT: usize = 256 * 1024;

/// `SetEncodings` message type.
const SET_ENCODINGS: u8 = 2;
/// `ClientCutText` message type.
const CLIENT_CUT_TEXT: u8 = 6;
/// `Fence` message type (TigerVNC).
const FENCE: u8 = 248;
/// `SetDesktopSize` message type.
const SET_DESKTOP_SIZE: u8 = 251;

/// Fixed handshake size: 12-byte version + 1-byte security type + 1-byte ClientInit.
const HANDSHAKE_LEN: usize = 12 + 1 + 1;

/// Error for unframeable or over-cap client bytes.
///
/// PARITY: upstream `ValueError("clipboard message too large")` and
/// `ValueError(f"unknown RFB client message type {t}")`; message text is
/// mirrored exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RfbFilterError {
    /// Client-declared clipboard length exceeds [`MAX_CUT_TEXT`].
    ClipboardTooLarge,
    /// No frame layout exists for this client message type.
    UnknownMessageType(u8),
}

impl fmt::Display for RfbFilterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClipboardTooLarge => f.write_str("clipboard message too large"),
            Self::UnknownMessageType(t) => {
                write!(f, "unknown RFB client message type {t}")
            }
        }
    }
}

impl std::error::Error for RfbFilterError {}

/// Fixed-length client messages: type -> total length including the type byte.
///
/// PARITY: `_FIXED = {0: 20, 3: 10, 4: 8, 5: 6, 150: 10, 255: 12}`.
pub fn fixed_length(message_type: u8) -> Option<usize> {
    match message_type {
        0 => Some(20),  // SetPixelFormat
        3 => Some(10),  // FramebufferUpdateRequest
        4 => Some(8),   // KeyEvent
        5 => Some(6),   // PointerEvent
        150 => Some(10), // EnableContinuousUpdates
        255 => Some(12), // QEMU client message (sub-type 0 = Extended KeyEvent)
        _ => None,
    }
}

/// Input message types, gated on the lease: KeyEvent, PointerEvent,
/// ClientCutText, SetDesktopSize, QEMU Extended KeyEvent.
///
/// PARITY: `_INPUT_TYPES = {4, 5, 6, 251, 255}`.
pub fn is_input_type(message_type: u8) -> bool {
    matches!(message_type, 4 | 5 | 6 | 251 | 255)
}

/// Feed client bytes; return the bytes allowed to reach Xvnc.
///
/// `allow_input` is consulted per message so a lease flip mid-stream applies
/// to the very next key or pointer event.
///
/// PARITY: `RfbClientFilter.__init__` / `feed` / `_message_length`.
pub struct RfbClientFilter {
    allow_input: Box<dyn Fn() -> bool>,
    buf: Vec<u8>,
    handshake_left: usize,
}

impl RfbClientFilter {
    /// Create a filter. `allow_input` mirrors the upstream callable.
    pub fn new(allow_input: impl Fn() -> bool + 'static) -> Self {
        Self {
            allow_input: Box::new(allow_input),
            buf: Vec::new(),
            handshake_left: HANDSHAKE_LEN,
        }
    }

    /// Bytes still expected before normal framing starts (handshake remainder).
    pub fn handshake_left(&self) -> usize {
        self.handshake_left
    }

    /// Bytes buffered awaiting a complete frame.
    pub fn pending_len(&self) -> usize {
        self.buf.len()
    }

    /// Total framed length of the message at the head of the buffer, or `None`
    /// when more bytes are needed to decide.
    fn message_length(&self) -> Result<Option<usize>, RfbFilterError> {
        let t = self.buf[0];
        if let Some(len) = fixed_length(t) {
            return Ok(Some(len));
        }
        if t == SET_ENCODINGS {
            if self.buf.len() < 4 {
                return Ok(None);
            }
            let n = u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize;
            return Ok(Some(4 + 4 * n));
        }
        if t == CLIENT_CUT_TEXT {
            if self.buf.len() < 8 {
                return Ok(None);
            }
            let n = i32::from_be_bytes([self.buf[4], self.buf[5], self.buf[6], self.buf[7]]) as i64;
            // Extended clipboard (RFB 3.8 + TigerVNC): negative length, |n| bytes follow.
            if n.abs() as usize > MAX_CUT_TEXT {
                return Err(RfbFilterError::ClipboardTooLarge);
            }
            return Ok(Some(8 + n.unsigned_abs() as usize));
        }
        if t == FENCE {
            if self.buf.len() < 9 {
                return Ok(None);
            }
            return Ok(Some(9 + self.buf[8] as usize));
        }
        if t == SET_DESKTOP_SIZE {
            if self.buf.len() < 8 {
                return Ok(None);
            }
            return Ok(Some(8 + 16 * self.buf[6] as usize));
        }
        // Unknown client message: we cannot frame it, and forwarding blind
        // would let an input message hide behind it. The caller drops the rest
        // of the stream; the viewer reconnects.
        Err(RfbFilterError::UnknownMessageType(t))
    }

    /// Push `chunk` through the filter; returns bytes allowed to reach Xvnc.
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<u8>, RfbFilterError> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        if self.handshake_left > 0 {
            let take = self.handshake_left.min(self.buf.len());
            if take > 0 {
                let mut head: Vec<u8> = self.buf[..take].to_vec();
                // ClientInit shared-flag: force shared so a human viewer never
                // disconnects the agent's watcher or another observer (Xvnc
                // also runs -AlwaysShared; belt and braces at zero cost).
                if self.handshake_left - take == 0 {
                    if let Some(last) = head.last_mut() {
                        *last = 1;
                    }
                }
                out.extend_from_slice(&head);
                self.buf.drain(..take);
                self.handshake_left -= take;
            }
            if self.handshake_left > 0 {
                return Ok(out);
            }
        }
        while !self.buf.is_empty() {
            let length = match self.message_length()? {
                Some(n) => n,
                None => break,
            };
            if self.buf.len() < length {
                break;
            }
            let msg: Vec<u8> = self.buf[..length].to_vec();
            self.buf.drain(..length);
            if is_input_type(msg[0]) && !(self.allow_input)() {
                continue;
            }
            out.extend_from_slice(&msg);
        }
        Ok(out)
    }
}
