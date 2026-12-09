//! Port of `plugins/platforms/discord/adapter_voice_info.py` (pinned `a6d60ed`).
//!
//! Who is in the bot's Discord voice channel, who is speaking, and the prompt context built from
//! them. A programmatic join binds its text channel on every path; moving to a different text channel
//! discards speech captured for the old one and drops the old source unless a new one is given.
//!
//! Divergences: upstream is a mixin over async voice clients and a locked receiver. Here the host
//! supplies the connected-channel snapshot, the receiver's packet-time snapshot, the monotonic time,
//! and the pending-input discard hook; no lock or clock lives in this module. `voice_sources` carries
//! JSON values so the caller keeps its own source shape.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// Seconds a last-packet timestamp stays "speaking" (upstream's strict `< 2.0` window).
pub const SPEAKING_WINDOW_SECS: f64 = 2.0;

/// One member of the connected voice channel, as Discord reports them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceMember {
    pub id: u64,
    pub display_name: String,
    pub is_bot: bool,
}

/// The connected channel and its members.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceChannel {
    pub name: String,
    pub members: Vec<VoiceMember>,
}

/// A voice client: absence from the map is no client, and `connected` plus `channel` gate the info.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VoiceClient {
    pub connected: bool,
    pub channel: Option<VoiceChannel>,
}

/// The receiver's packet-time snapshot: last packet per SSRC and the user behind each SSRC.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VoiceReceiver {
    pub last_packet_time: BTreeMap<u32, f64>,
    pub ssrc_to_user: BTreeMap<u32, u64>,
}

/// One member in the voice-channel info returned to status and prompt builders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceMemberInfo {
    pub user_id: u64,
    pub display_name: String,
    pub is_bot: bool,
    pub is_speaking: bool,
}

/// Voice-channel info: name, non-bot members and count, and the speaking user count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceChannelInfo {
    pub channel_name: String,
    pub member_count: usize,
    pub members: Vec<VoiceMemberInfo>,
    pub speaking_count: usize,
}

/// The adapter state the voice-info helpers read or change.
#[derive(Debug, Clone, Default)]
pub struct VoiceInfoState {
    pub voice_clients: BTreeMap<u64, VoiceClient>,
    pub voice_receivers: BTreeMap<u64, VoiceReceiver>,
    /// Transcription text channel bound to each programmatic join.
    pub voice_text_channels: BTreeMap<u64, u64>,
    /// Transcription source bound to each join, kept as JSON so the caller owns its shape.
    pub voice_sources: BTreeMap<u64, Value>,
    /// The bot's own user id; that member is never listed.
    pub bot_user_id: Option<u64>,
}

impl VoiceInfoState {
    /// Bind a programmatic join's transcription channel and source on every path.
    pub fn bind_voice_text_channel(
        &mut self,
        guild_id: u64,
        text_channel_id: Option<u64>,
        source: Option<Value>,
        discard_pending_voice_input: impl FnOnce(u64),
    ) {
        if let Some(channel_id) = text_channel_id {
            if self
                .voice_text_channels
                .get(&guild_id)
                .is_some_and(|previous| *previous != channel_id)
            {
                discard_pending_voice_input(guild_id);
                if source.is_none() {
                    self.voice_sources.remove(&guild_id);
                }
            }
            self.voice_text_channels.insert(guild_id, channel_id);
        }
        if let Some(source) = source {
            self.voice_sources.insert(guild_id, source);
        }
    }

    /// Voice info or `None` when the guild has no connected channel.
    pub fn get_voice_channel_info(&self, guild_id: u64, now: f64) -> Option<VoiceChannelInfo> {
        let client = self.voice_clients.get(&guild_id)?;
        if !client.connected {
            return None;
        }
        let channel = client.channel.as_ref()?;

        let speaking = self.speaking_user_ids(guild_id, now);
        let mut members = Vec::new();
        for member in &channel.members {
            if self.bot_user_id == Some(member.id) {
                continue;
            }
            members.push(VoiceMemberInfo {
                user_id: member.id,
                display_name: member.display_name.clone(),
                is_bot: member.is_bot,
                is_speaking: speaking.contains(&member.id),
            });
        }
        Some(VoiceChannelInfo {
            channel_name: channel.name.clone(),
            member_count: members.len(),
            speaking_count: speaking.len(),
            members,
        })
    }

    /// Human-readable voice-channel context for prompt injection; empty when not connected.
    pub fn get_voice_channel_context(&self, guild_id: u64, now: f64) -> String {
        let Some(info) = self.get_voice_channel_info(guild_id, now) else {
            return String::new();
        };
        let mut parts = vec![format!(
            "[Voice channel: #{} — {} participant(s)]",
            info.channel_name, info.member_count
        )];
        for member in &info.members {
            let status = if member.is_speaking {
                " (speaking)"
            } else {
                ""
            };
            parts.push(format!("  - {}{status}", member.display_name));
        }
        parts.join("\n")
    }

    fn speaking_user_ids(&self, guild_id: u64, now: f64) -> BTreeSet<u64> {
        let Some(receiver) = self.voice_receivers.get(&guild_id) else {
            return BTreeSet::new();
        };
        let mut speaking = BTreeSet::new();
        for (&ssrc, &last_t) in &receiver.last_packet_time {
            if now - last_t < SPEAKING_WINDOW_SECS {
                if let Some(&user_id) = receiver.ssrc_to_user.get(&ssrc) {
                    speaking.insert(user_id);
                }
            }
        }
        speaking
    }
}
