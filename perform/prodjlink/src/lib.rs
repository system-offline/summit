//! Passive Pro DJ Link listener (perform/PIONEER.md §3, perform/CONTROLLERS.md "Pro DJ Link"):
//! detect CDJs/XDJs/DJMs on the network and follow their beat, tempo, position, play and on-air
//! state, so Summit's lighting can follow other DJs. Summit never announces itself and never
//! transmits on the link.

pub mod link;
pub mod listener;
pub mod matcher;
pub mod packet;
#[cfg(feature = "lighting")]
pub mod source;

pub use link::{Link, Player};
pub use listener::{DeckAssign, Listener, Shared, DECKS};
#[cfg(feature = "lighting")]
pub use source::LinkDeckSource;
