// SPDX-License-Identifier: MIT
//! Textes dessinés à la main sur une surface : tenir dans la place donnée.

/// `s` raccourci, avec des points de suspension, pour tenir dans `max` pixels.
/// `advance` donne la largeur d'une lettre dans la police de l'appelant.
pub fn clip(s: &str, max: i32, advance: &dyn Fn(&str) -> i32) -> String {
    let width = |c: char| advance(c.encode_utf8(&mut [0; 4]));
    if s.chars().map(width).sum::<i32>() <= max {
        return s.to_string();
    }
    let mut used = width('…');
    let mut out: String = s
        .chars()
        .take_while(|c| {
            used += width(*c);
            used <= max
        })
        .collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_are_clipped_to_the_room_they_have() {
        let adv = |_: &str| 10;
        assert_eq!(clip("court", 50, &adv), "court");
        assert_eq!(clip("wikipedia_fr", 50, &adv), "wiki…");
    }
}
