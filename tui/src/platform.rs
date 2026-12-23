use ratatui::{
    style::{Color, Modifier, Style},
    text::Span,
};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Platform {
    Messenger,
    Discord,
    /// A connector that named a platform this build does not know.
    Other,
}

impl Platform {
    /// The name used on the wire, on the command line and in chat keys.
    pub fn name(self) -> &'static str {
        match self {
            Self::Messenger => "messenger",
            Self::Discord => "discord",
            Self::Other => "other",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "messenger" => Some(Self::Messenger),
            "discord" => Some(Self::Discord),
            _ => None,
        }
    }

    /// The name people read.
    pub fn label(self) -> &'static str {
        match self {
            Self::Messenger => "Messenger",
            Self::Discord => "Discord",
            Self::Other => "Other",
        }
    }

    pub fn badge_text(self) -> &'static str {
        match self {
            Self::Messenger => "[M]",
            Self::Discord => "[D]",
            Self::Other => "[•]",
        }
    }

    pub fn color(self) -> Color {
        match self {
            Self::Messenger => Color::LightBlue,
            Self::Discord => Color::LightMagenta,
            Self::Other => Color::DarkGray,
        }
    }

    pub fn badge_span(self) -> Span<'static> {
        Span::styled(
            self.badge_text(),
            Style::default()
                .fg(self.color())
                .add_modifier(Modifier::BOLD),
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum PlatformFilter {
    #[default]
    All,
    Messenger,
    Discord,
}

impl PlatformFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Messenger,
            Self::Messenger => Self::Discord,
            Self::Discord => Self::All,
        }
    }

    pub fn matches(self, platform: Platform) -> bool {
        match self {
            Self::All => true,
            Self::Messenger => platform == Platform::Messenger,
            Self::Discord => platform == Platform::Discord,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Messenger => "Messenger",
            Self::Discord => "Discord",
        }
    }

    pub fn color(self) -> Color {
        match self {
            Self::All => Color::DarkGray,
            Self::Messenger => Platform::Messenger.color(),
            Self::Discord => Platform::Discord.color(),
        }
    }

    pub fn from_arg(s: &str) -> Option<Self> {
        match s.to_lowercase().as_str() {
            "a" | "all" => Some(Self::All),
            "m" | "meta" | "fb" | "messenger" => Some(Self::Messenger),
            "d" | "discord" => Some(Self::Discord),
            _ => None,
        }
    }
}

/// The state of a connector's link to its service, as the footer dot and `/status` show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkState {
    Checking,
    Connected,
    LoggedOut(String),
    Offline,
}

impl LinkState {
    pub fn dot_color(&self) -> Color {
        match self {
            Self::Connected => Color::Green,
            Self::LoggedOut(_) => Color::Yellow,
            Self::Offline => Color::Red,
            Self::Checking => Color::DarkGray,
        }
    }

    /// The footer's `M●` for a platform.
    pub fn dot_spans(&self, platform: Platform) -> Vec<Span<'static>> {
        let letter = &platform.badge_text()[1..2];
        vec![
            Span::styled(letter.to_string(), Style::default().fg(Color::DarkGray)),
            Span::styled("●", Style::default().fg(self.dot_color())),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_dot_names_its_platform() {
        let text = |s: &LinkState, p| {
            s.dot_spans(p)
                .iter()
                .map(|s| s.content.to_string())
                .collect::<String>()
        };
        assert_eq!(text(&LinkState::Connected, Platform::Messenger), "M●");
        assert_eq!(text(&LinkState::Offline, Platform::Discord), "D●");
    }

    #[test]
    fn platform_filter_cycles_cleanly() {
        let f = PlatformFilter::All;
        assert_eq!(f.next(), PlatformFilter::Messenger);
        assert_eq!(f.next().next(), PlatformFilter::Discord);
        assert_eq!(f.next().next().next(), PlatformFilter::All);
    }

    #[test]
    fn platforms_are_named_on_the_wire_and_read_back() {
        assert_eq!(Platform::from_name("discord"), Some(Platform::Discord));
        assert_eq!(Platform::from_name("messenger"), Some(Platform::Messenger));
        assert_eq!(Platform::from_name("zalo"), None);
        for p in [Platform::Messenger, Platform::Discord] {
            assert_eq!(Platform::from_name(p.name()), Some(p));
        }
        assert_eq!(PlatformFilter::from_arg("d"), Some(PlatformFilter::Discord));
        assert_eq!(PlatformFilter::from_arg("zalo"), None);
    }
}
