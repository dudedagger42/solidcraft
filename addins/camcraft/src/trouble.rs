//! Why something did not work, and whose words say so. CamCraft's text is kept exactly as it came;
//! ours is always labelled as ours.

use craft_addin::{Failure, Value, refuse, stopped};

#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// This add-in's own message.
    Ours(String),
    /// A refusal of CamCraft: its text word for word and its findings in its order.
    CamCraft { text: String, findings: Vec<Value> },
    /// CamCraft ended or had to be ended. The message is ours.
    Lost(String),
    /// The user pressed Stop.
    Stopped,
}

pub const FROM_CAMCRAFT: &str = "CamCraft says";
pub const FROM_US: &str = "Add-in message (not from CamCraft)";

impl Trouble {
    pub fn ours(text: impl Into<String>) -> Self {
        Self::Ours(text.into())
    }

    /// Who is speaking, for the panels.
    pub fn label(&self) -> &'static str {
        match self {
            Self::CamCraft { .. } => FROM_CAMCRAFT,
            _ => FROM_US,
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Ours(t) | Self::Lost(t) | Self::CamCraft { text: t, .. } => t,
            Self::Stopped => "Stopped.",
        }
    }

    pub fn findings(&self) -> &[Value] {
        match self {
            Self::CamCraft { findings, .. } => findings,
            _ => &[],
        }
    }

    /// The same for the host. The message stays word for word; who said it goes in the detail.
    pub fn failure(&self) -> Failure {
        match self {
            Self::Stopped => stopped(),
            Self::CamCraft { text, .. } => refuse("camcraft.refused", text, "").with_detail(FROM_CAMCRAFT),
            Self::Ours(text) => refuse("camcraft.addin", text, "").with_detail(FROM_US),
            Self::Lost(text) => refuse("camcraft.ended", text, "").with_detail(FROM_US),
        }
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.label(), self.text())
    }
}
