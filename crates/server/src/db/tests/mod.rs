mod orm_transaction;

use super::json_list_of_flags;
use hulahoop_core::RunFlag;

/// Rows keep the flags they were written with, `large_diff` among them; one
/// the server no longer knows is left out, and the rest of the row reads.
#[test]
fn a_row_that_held_large_diff_still_reads() {
    assert_eq!(
        json_list_of_flags(r#"["large_diff","touched_contract"]"#),
        vec![RunFlag::TouchedContract]
    );
}
