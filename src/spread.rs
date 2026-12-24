//! Which pages are side by side, and where each is on the screen.

use crate::shelf::Size;

/// A page whose size is not known yet has the shape of most of them.
pub const USUAL: Size = Size {
    width: 2,
    height: 3,
};

/// A rectangle on the screen, in its pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placed {
    pub page: usize,
    pub at: Rect,
}

/// The pages of each spread, in the order in which they are read.
pub type Spreads = Vec<Vec<usize>>;

/// One page after the other.
pub fn alone(count: usize) -> Spreads {
    (0..count).map(|page| vec![page]).collect()
}

/// Two by two, as in an open book. A drawing over two pages is alone. So is the
/// cover, unless the pairs are `shifted`: a book may come without it.
pub fn paired(sizes: &[Option<Size>], shifted: bool) -> Spreads {
    let is_wide = |page: usize| sizes[page].is_some_and(|size| size.width > size.height);
    let mut spreads = Spreads::new();
    let mut page = 0;
    while page < sizes.len() {
        let is_cover = page == 0 && !shifted;
        let next = page + 1;
        let is_alone = is_cover || is_wide(page) || next >= sizes.len() || is_wide(next);
        spreads.push(if is_alone {
            vec![page]
        } else {
            vec![page, next]
        });
        page = if is_alone { next } else { next + 1 };
    }
    spreads
}

/// Whether two upright pages fit side by side on a screen better than one.
pub fn has_room_for_two(screen: (f64, f64)) -> bool {
    let (width, height) = screen;
    let page = f64::from(USUAL.width) / f64::from(USUAL.height);
    // The two may be a little less high than one.
    width >= 0.75 * 2.0 * page * height
}

/// Places the pages of a spread, as large as the screen allows and equally
/// high, in its middle.
pub fn place(
    spread: &[usize],
    sizes: &[Option<Size>],
    right_to_left: bool,
    (width, height): (f64, f64),
) -> Vec<Placed> {
    let shape = |page: &usize| {
        let size = sizes.get(*page).copied().flatten().unwrap_or(USUAL);
        f64::from(size.width) / f64::from(size.height)
    };
    let total: f64 = spread.iter().map(shape).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    let page_height = height.min(width / total);
    let mut x = (width - total * page_height) / 2.0;
    let y = (height - page_height) / 2.0;
    let mut placed = Vec::new();
    let mut put = |page: &usize| {
        let at = Rect {
            x,
            y,
            width: shape(page) * page_height,
            height: page_height,
        };
        x += at.width;
        placed.push(Placed { page: *page, at });
    };
    if right_to_left {
        spread.iter().rev().for_each(&mut put);
        placed.reverse();
    } else {
        spread.iter().for_each(&mut put);
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    const UPRIGHT: Option<Size> = Some(Size {
        width: 1000,
        height: 1500,
    });
    const WIDE: Option<Size> = Some(Size {
        width: 2000,
        height: 1500,
    });

    #[test]
    fn a_wide_drawing_and_the_cover_are_alone() {
        let sizes = [
            UPRIGHT, UPRIGHT, None, UPRIGHT, WIDE, UPRIGHT, UPRIGHT, UPRIGHT,
        ];
        let expected: Spreads = vec![vec![0], vec![1, 2], vec![3], vec![4], vec![5, 6], vec![7]];
        assert_eq!(paired(&sizes, false), expected);
        let expected: Spreads = vec![vec![0, 1], vec![2, 3], vec![4], vec![5, 6], vec![7]];
        assert_eq!(paired(&sizes, true), expected);
        assert!(paired(&[], false).is_empty());
    }

    #[test]
    fn every_page_is_in_one_spread() {
        for count in 0..9 {
            for wide in 0..count {
                let mut sizes = vec![UPRIGHT; count];
                sizes[wide] = WIDE;
                for shifted in [false, true] {
                    let pages: Vec<usize> = paired(&sizes, shifted).concat();
                    assert_eq!(pages, (0..count).collect::<Vec<_>>());
                }
            }
        }
    }

    #[test]
    fn the_first_page_of_a_manga_is_on_the_right() {
        let sizes = [UPRIGHT, UPRIGHT];
        let placed = place(&[0, 1], &sizes, true, (1920.0, 1080.0));
        assert_eq!(placed[0].page, 0);
        assert!((placed[0].at.x - 960.0).abs() < 1e-6);
        assert!((placed[1].at.x - 240.0).abs() < 1e-6);
        let placed = place(&[0, 1], &sizes, false, (1920.0, 1080.0));
        assert!((placed[0].at.x - 240.0).abs() < 1e-6);
        // On a narrow screen, the width decides.
        let placed = place(&[0, 1], &sizes, false, (1200.0, 1080.0));
        assert!((placed[0].at.height - 900.0).abs() < 1e-6);
        assert!((placed[0].at.y - 90.0).abs() < 1e-6);
    }

    #[test]
    fn a_tablet_held_upright_shows_one_page() {
        assert!(has_room_for_two((1920.0, 1080.0)));
        assert!(has_room_for_two((1024.0, 768.0)));
        assert!(!has_room_for_two((800.0, 1280.0)));
    }
}
