//! A window that draws its own grid from the workspace's data (#115): the replica it holds,
//! and the window that lays it out, draws it and turns the person's input into actions.

pub mod client;
pub mod replica;
pub mod window;

pub use client::Client;
pub use replica::{Applied, Doc, Problem, Replica, Splice};
pub use window::{Hit, Kept, Out, Window};
