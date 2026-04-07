//! Fixture crate used by the integration tests.

/// Re-exports the main demo type from the root module.
pub use demo::PublicThing as Thing;

/// Re-exports the demo trait from the root module.
pub use demo::Describable as DescribeTrait;

/// This item is disabled and should not appear in generated docs.
#[cfg(any())]
pub fn hidden_by_cfg() {}

/// A sample module with several public API items.
pub mod demo {
    /// Stores a string value for demonstration purposes.
    pub struct PublicThing {
        /// The stored string value.
        pub value: String,
    }

    impl PublicThing {
        /// Creates a new value wrapper.
        pub fn new(value: impl Into<String>) -> Self {
            Self {
                value: value.into(),
            }
        }

        /// Returns the stored string slice.
        pub fn value(&self) -> &str {
            &self.value
        }
    }

    /// Describes the example mode selected by the caller.
    pub enum ExampleMode {
        /// Uses the default behavior.
        Basic,
        /// Uses an explicitly named variant.
        Named {
            /// The label attached to the mode.
            label: String,
        },
    }

    /// A trait used to verify associated items and implementations.
    pub trait Describable {
        /// Returns a human-readable label.
        fn describe(&self) -> String;
    }

    impl Describable for PublicThing {
        /// Produces a short description of the value.
        fn describe(&self) -> String {
            format!("PublicThing({})", self.value)
        }
    }

    /// Builds a default example value.
    pub fn make_demo() -> PublicThing {
        PublicThing::new("demo")
    }

    /// The default label used by the fixture.
    pub const DEFAULT_LABEL: &str = "demo";

    /// The commonly used string alias in the fixture.
    pub type Label = String;

    /// This item is disabled and should not appear in generated docs.
    #[cfg(any())]
    pub const DISABLED: &str = "disabled";
}
