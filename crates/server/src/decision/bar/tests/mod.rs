use super::*;

#[test]
fn a_bar_in_the_range_is_kept_to_two_decimals() {
    for (given, kept) in [
        (0.5, 0.5),
        (0.8, 0.8),
        (0.834, 0.83),
        (0.99, 0.99),
        (0.994, 0.99),
    ] {
        assert_eq!(Bar::new(given).unwrap().value(), kept, "{given}");
    }
}

#[test]
fn a_bar_outside_the_range_is_refused_with_the_number_given() {
    for (given, said) in [
        (0.49, "0.49"),
        (0.995, "0.995"),
        (1.0, "1"),
        (f64::NAN, "NaN"),
        (f64::INFINITY, "inf"),
    ] {
        assert_eq!(
            Bar::new(given).unwrap_err().to_string(),
            format!(
                "how sure the decision model must be is a number from 0.50 to 0.99; {said} is outside it"
            )
        );
    }
}

#[test]
fn a_connection_without_a_bar_or_with_a_wrong_one_has_the_default() {
    for stored in [None, Some(7.0), Some(0.0), Some(f64::NAN)] {
        assert_eq!(Bar::stored(stored), Bar::DEFAULT, "{stored:?}");
    }
    assert_eq!(Bar::stored(Some(0.9)).value(), 0.9);
    assert_eq!(Bar::DEFAULT.value(), 0.8);
}

#[test]
fn an_answer_clears_the_bar_at_it_and_above_it() {
    let bar = Bar::new(0.85).unwrap();
    assert!(bar.clears(0.85));
    assert!(bar.clears(0.9));
    assert!(!bar.clears(0.84));
    assert!(!bar.clears(f64::NAN));
}
