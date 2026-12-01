derive_under_test::options! {
    pub verbose@: _ { short = 'v'; long = "verbose"; hidden = false; },
    r#type@: [json | toml | yaml] { default = "json\n"; aliases("kind", r"format",); },
    level@: u8 { range 0..=0xff; default = 3; nested(a: _, b: &'a str { long = "b"; }); },
    path@: &'static Path { long = "path"; range 1_0..2_0; default = -1.5; },
}
