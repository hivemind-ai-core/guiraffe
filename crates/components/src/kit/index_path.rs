pub use crate::kit::base::IndexPath;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_export_is_the_base_type() {
        fn accepts_base(_: crate::kit::base::IndexPath) {}

        let legacy: crate::kit::IndexPath = IndexPath::new(2).section(1).column(3);
        accepts_base(legacy);
    }
}
