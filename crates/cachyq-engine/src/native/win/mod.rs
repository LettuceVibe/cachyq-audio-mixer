//! The Windows halves of the native backend's seams: the block clock with
//! the scheduler registration and the hardware streams (W3), and the
//! driver port, the endpoint list, the sessions and the policy call (W4).

pub mod cables;
pub mod clock;
mod com;
pub mod devices;
pub mod driver;
pub mod memory;
pub mod policy;
pub mod sessions;
pub mod wasapi;
