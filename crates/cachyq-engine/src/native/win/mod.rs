//! The Windows halves of the native backend's seams. This step holds the
//! two that belong to the real-time path: the block clock with the
//! scheduler registration, and the hardware streams the device I/O threads
//! serve. The driver port, the endpoint list, the sessions and the policy
//! interface come with the rest of the backend.

pub mod clock;
pub mod wasapi;
