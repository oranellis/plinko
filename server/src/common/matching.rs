//! Giving each of several slots its own candidate, so nobody fills two.

// distinct {{{
/// Whether every slot can have one of its candidates with no candidate taking two slots
pub fn distinct<T: PartialEq + Copy>(slots: &[Vec<T>]) -> bool {
    let mut owners: Vec<(T, usize)> = Vec::new();
    (0..slots.len()).all(|slot| take(slot, slots, &mut owners, &mut Vec::new()))
}

/// Finds `slot` a candidate, moving whoever holds one along to another of theirs if need be
fn take<T: PartialEq + Copy>(
    slot: usize,
    slots: &[Vec<T>],
    owners: &mut Vec<(T, usize)>,
    tried: &mut Vec<T>,
) -> bool {
    for candidate in &slots[slot] {
        if tried.contains(candidate) {
            continue;
        }
        tried.push(*candidate);
        match owners.iter().position(|(c, _)| c == candidate) {
            None => {
                owners.push((*candidate, slot));
                return true;
            }
            Some(at) => {
                let holder = owners[at].1;
                if take(holder, slots, owners, tried) {
                    if let Some(at) = owners.iter().position(|(c, _)| c == candidate) {
                        owners[at].1 = slot;
                    }
                    return true;
                }
            }
        }
    }
    false
}
// }}}

// tests {{{
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_get_different_candidates_when_there_is_a_way() {
        assert!(distinct::<u8>(&[]));
        assert!(distinct(&[vec![1], vec![2]]));
        assert!(!distinct(&[vec![1], vec![1]]));
        // the first slot has to give way to the second
        assert!(distinct(&[vec![1, 2], vec![1]]));
        assert!(distinct(&[vec![1, 2], vec![2, 3], vec![1]]));
        assert!(!distinct(&[vec![1, 2], vec![1, 2], vec![1, 2]]));
        assert!(!distinct(&[vec![1, 2, 3], vec![1], vec![1]]));
        assert!(!distinct::<u8>(&[vec![]]));
    }
}
// }}}
