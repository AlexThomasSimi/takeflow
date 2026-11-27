//! Keyboard focus over the rows a dialog draws. The dialog knows how many rows it
//! has and paints the ring; every rule about where an arrow key lands lives here,
//! so two lists cannot drift into two behaviours.

/// A cursor over `len` rows, remembered as an index that is allowed to sit past
/// the end after the list shrinks: it is clamped when read, so a row vanishing
/// under the cursor leaves it at the bottom instead of jumping back to the top.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Focus(Option<usize>);

impl Focus {
    /// No row focused — where a dialog starts, so Enter still means the dialog's
    /// own action until an arrow key picks a row.
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// The row under the cursor, clamped to the list as it is now. `None` when
    /// nothing is focused or the list has no rows to focus.
    pub fn resolve(self, len: usize) -> Option<usize> {
        let index = self.0?;
        if len == 0 {
            return None;
        }
        Some(index.min(len - 1))
    }

    /// Moves `delta` rows through a list of `len`, entering at the first row when
    /// stepping down and at the last when stepping up. It stops at the ends rather
    /// than wrapping, so holding an arrow key never jumps across the list.
    pub fn step(&mut self, len: usize, delta: isize) {
        if len == 0 {
            self.0 = None;
            return;
        }
        if delta == 0 {
            return;
        }
        let last = len as isize - 1;
        let next = match self.resolve(len) {
            Some(index) => index as isize + delta,
            None if delta > 0 => 0,
            None => last,
        };
        self.0 = Some(next.clamp(0, last) as usize);
    }
}
