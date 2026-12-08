//! Shared logic for DSGVO: normalization of Deployment manifests and the git-backed snapshot store.

pub mod normalize;
pub mod store;

pub use normalize::{normalize, to_yaml};
pub use store::{Entry, GitStore, Revision};
