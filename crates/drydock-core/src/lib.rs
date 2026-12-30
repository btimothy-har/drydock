//! What both programs use: the contracts' types, the paths, the process runner, the state
//! file. Nothing here is the business of one side alone.

pub mod cli;
pub mod error;
pub mod files;
pub mod moving;
pub mod paths;
pub mod process;
pub mod request;
pub mod sha256;
pub mod state;
pub mod system;
pub mod types;
