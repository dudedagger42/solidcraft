//! `camcraft-addin`: connects SolidCraft's add-in system to an installed, unmodified CamCraft.
//!
//! The add-in protocol is a draft (major 0). This program links no CamCraft code. It starts the
//! user's own `camcraft-cli mcp` and asks it to do all planning, checking and posting; what it adds
//! is the panels, the face match, the picture of the toolpath and the clicks before a file is written.
//!
//! - [`mcp_client`]: the child process and JSON-RPC over its stdin and stdout
//! - [`tools`]: the only CamCraft tools this program may call
//! - [`job`]: the steps of one pocket job, and what makes them out of date
//! - [`pick`]: which CamCraft face a picked SolidCraft face is
//! - [`cl_text`]: reads CamCraft's toolpath text
//! - [`post`]: the confirm steps for the machine and the G-code file
//! - [`host_requests`]: what SolidCraft cannot do for us yet, behind a trait
//! - [`demo`]: made-up data to look at the panels without CamCraft
//! - [`app`] and [`ui`]: the add-in's commands and panels

pub mod app;
pub mod cl_text;
pub mod demo;
pub mod host_requests;
pub mod job;
pub mod mcp_client;
pub mod pick;
pub mod post;
pub mod tools;
pub mod trouble;
pub mod ui;
