//! Notree 核心：文档模型、XML 格式、持久化与恢复。
//!
//! 本 crate 不依赖 GTK，可在测试、CLI 与桌面应用中复用。

pub mod error;
pub mod git;
pub mod model;
pub mod paths;
pub mod recovery;
pub mod store;
pub mod workspace;
pub mod xml;

pub use error::{Error, Result};
pub use model::*;
pub use workspace::Workspace;
