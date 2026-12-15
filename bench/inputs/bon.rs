mod case@ {
    use derive_under_test::{Builder, bon, builder};

    #[derive(Builder)]
    pub struct User@ {
        pub name: String,
        pub is_admin: bool,
        pub level: Option<u32>,
    }

    #[builder]
    pub fn greet@(name: &str, level: Option<u32>) -> String {
        format!("{name}:{}", level.unwrap_or(0))
    }

    pub struct Service@ {
        pub name: String,
    }

    #[bon]
    impl Service@ {
        #[builder]
        fn new@(name: String) -> Self {
            Self { name }
        }

        #[builder]
        fn greet@(&self, target: &str) -> String {
            format!("{} -> {target}", self.name)
        }
    }

    pub fn collections@(
    ) -> (
        std::collections::BTreeMap<String, u32>,
        std::collections::BTreeSet<u32>,
    ) {
        (
            derive_under_test::map! { "a": 1u32, "b": 2u32, },
            derive_under_test::set![1u32, 2u32,],
        )
    }

    #[derive_under_test::__privatize]
    fn hidden@() -> u32 {
        7
    }
}
