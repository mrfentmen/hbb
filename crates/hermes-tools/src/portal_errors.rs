//! Portal connector error taxonomy, ported from
//! `tools/connectors/portal/errors.py` @ a6d60ed.
//!
//! Upstream defines three marker classes: `InvalidConnectorSlug(ValueError)`,
//! `PortalConnectorUnavailable(ToolGatewayError)`, and
//! `PortalToolsUnavailable(PortalConnectorUnavailable)`. Rust has no class
//! inheritance, so the hierarchy is one enum plus predicates that mirror the
//! upstream `except` relationships. The carried fields are exactly the ones
//! `ToolGatewayError.__init__` sets. The gateway error parser itself belongs
//! to `tools.connectors.gateway.errors`, not this module.

use std::fmt;

/// Field bundle set by `ToolGatewayError.__init__` and inherited by both
/// gateway-derived portal errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolGatewayErrorFields {
    pub code: String,
    pub status: Option<u16>,
    pub request_id: Option<String>,
    pub retryable: bool,
}

impl Default for ToolGatewayErrorFields {
    fn default() -> Self {
        Self {
            code: "GATEWAY_ERROR".to_string(),
            status: None,
            request_id: None,
            retryable: false,
        }
    }
}

/// The three portal error classes and their catch relationships.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortalError {
    /// `InvalidConnectorSlug(ValueError)`; raised by `validate_slug`.
    InvalidConnectorSlug(String),
    /// `PortalConnectorUnavailable(ToolGatewayError)`.
    PortalConnectorUnavailable {
        message: String,
        gateway: ToolGatewayErrorFields,
    },
    /// `PortalToolsUnavailable(PortalConnectorUnavailable)`.
    PortalToolsUnavailable {
        message: String,
        gateway: ToolGatewayErrorFields,
    },
}

impl PortalError {
    /// `InvalidConnectorSlug("connector must be a slug")`.
    pub fn invalid_connector_slug(message: impl Into<String>) -> Self {
        Self::InvalidConnectorSlug(message.into())
    }

    pub fn portal_connector_unavailable(
        message: impl Into<String>,
        gateway: ToolGatewayErrorFields,
    ) -> Self {
        Self::PortalConnectorUnavailable {
            message: message.into(),
            gateway,
        }
    }

    pub fn portal_tools_unavailable(
        message: impl Into<String>,
        gateway: ToolGatewayErrorFields,
    ) -> Self {
        Self::PortalToolsUnavailable {
            message: message.into(),
            gateway,
        }
    }

    /// Upstream `str(exc)`: the constructor message, nothing else.
    pub fn message(&self) -> &str {
        match self {
            Self::InvalidConnectorSlug(message)
            | Self::PortalConnectorUnavailable { message, .. }
            | Self::PortalToolsUnavailable { message, .. } => message,
        }
    }

    /// The inherited gateway fields; absent on the `ValueError` subclass.
    pub fn gateway_fields(&self) -> Option<&ToolGatewayErrorFields> {
        match self {
            Self::InvalidConnectorSlug(_) => None,
            Self::PortalConnectorUnavailable { gateway, .. }
            | Self::PortalToolsUnavailable { gateway, .. } => Some(gateway),
        }
    }

    /// `except InvalidConnectorSlug`.
    pub fn is_invalid_connector_slug(&self) -> bool {
        matches!(self, Self::InvalidConnectorSlug(_))
    }

    /// `except PortalConnectorUnavailable` catches both portal subclasses.
    pub fn is_portal_connector_unavailable(&self) -> bool {
        matches!(
            self,
            Self::PortalConnectorUnavailable { .. } | Self::PortalToolsUnavailable { .. }
        )
    }

    /// `except PortalToolsUnavailable` catches only the leaf.
    pub fn is_portal_tools_unavailable(&self) -> bool {
        matches!(self, Self::PortalToolsUnavailable { .. })
    }
}

impl fmt::Display for PortalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for PortalError {}
