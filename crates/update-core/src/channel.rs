// SPDX-FileCopyrightText: The halogenOS Project
// SPDX-License-Identifier: GPL-3.0-only

use std::error::Error;
use std::fmt;
use std::str::FromStr;

use release::BuildKind;

/// The kinds of build offered to a phone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    /// Test builds and every kind closer to a release.
    Test,
    /// Release candidates and releases.
    ReleaseCandidate,
    /// Releases only.
    Release,
}

impl Channel {
    /// Every channel.
    pub const ALL: [Self; 3] = [Self::Test, Self::ReleaseCandidate, Self::Release];

    /// The name of the channel, as a person types it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::ReleaseCandidate => "release-candidate",
            Self::Release => "release",
        }
    }

    /// Whether the channel offers builds of `kind`: each channel offers one kind and every kind
    /// closer to a release, so a phone on the test channel still gets the next release.
    #[must_use]
    pub fn accepts(self, kind: BuildKind) -> bool {
        match (self, kind) {
            (Self::Test, _)
            | (Self::ReleaseCandidate, BuildKind::ReleaseCandidate | BuildKind::Release)
            | (Self::Release, BuildKind::Release) => true,
            (Self::ReleaseCandidate | Self::Release, BuildKind::Test)
            | (Self::Release, BuildKind::ReleaseCandidate) => false,
        }
    }
}

impl FromStr for Channel {
    type Err = UnknownChannel;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|channel| channel.name() == text)
            .ok_or_else(|| UnknownChannel {
                text: text.to_owned(),
            })
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A text that does not match a channel.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnknownChannel {
    /// The text that was read.
    pub text: String,
}

impl fmt::Display for UnknownChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} is not the name of a channel", self.text)
    }
}

impl Error for UnknownChannel {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_channel_takes_its_kind_and_the_kinds_closer_to_a_release() {
        let kinds = [
            BuildKind::Test,
            BuildKind::ReleaseCandidate,
            BuildKind::Release,
        ];
        let taken = |channel: Channel| -> Vec<BuildKind> {
            kinds
                .into_iter()
                .filter(|kind| channel.accepts(*kind))
                .collect()
        };
        assert_eq!(taken(Channel::Test), kinds);
        assert_eq!(
            taken(Channel::ReleaseCandidate),
            [BuildKind::ReleaseCandidate, BuildKind::Release]
        );
        assert_eq!(taken(Channel::Release), [BuildKind::Release]);
    }

    #[test]
    fn a_channel_reads_back_from_its_name() {
        for channel in Channel::ALL {
            assert_eq!(channel.to_string().parse(), Ok(channel));
        }
        assert!("stable".parse::<Channel>().is_err());
    }
}
