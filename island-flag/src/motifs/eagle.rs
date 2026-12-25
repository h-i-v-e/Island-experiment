use super::{Artwork, regalia};

pub(super) fn draw<'a>(art: &mut Artwork, double: bool, choice: &impl Fn(&str) -> &'a str) {
    let [ink, accent, highlight, detail] = art.colors;
    let wing_angle = match choice("wings") {
        "raised" => "rotate(24 -16 0)",
        "swept" => "rotate(-14 -16 0)",
        _ => "",
    };
    let fit = match (choice("crown"), choice("wings")) {
        ("none", "raised") => "scale(.85)",
        ("none", _) => "translate(0 -9) scale(.85)",
        _ => "translate(0 9) scale(.85)",
    };
    art.group("bird", fit, |art| {
        art.mirrored(|art| art.group("wing", wing_angle, wing));
        art.group("left-claw", "", |art| talon(art, choice("left-claw")));
        art.group("right-claw", "scale(-1 1)", |art| {
            talon(art, choice("right-claw"))
        });
        art.group("tail", "", tail);
        if double {
            art.group("heads", "", |art| art.mirrored(head));
        } else {
            // Broader neck joins the breast without a mirrored second neck.
            art.path(
                ink,
                "M-12-55Q9-24-14-10L16 6L26-19L19-17L25-29L18-26Q11-40 7-61Z",
            );
            art.group("head", "translate(8 0)", head);
        }
        if choice("crown") != "none" {
            let pos = if double {
                "translate(0 -94) scale(.31)"
            } else {
                "translate(-13 -94) scale(.31)"
            };
            art.group("crown", pos, |art| {
                art.recolor([accent, ink, highlight, detail], |art| {
                    regalia::crown(art, choice("crown"))
                });
            });
        }
        if choice("shield") != "none" {
            art.group("breast", "translate(0 12) scale(.34)", |art| {
                art.recolor([highlight, accent, highlight, detail], |art| {
                    regalia::shield(art, choice("shield"))
                });
            });
        }
    });
}

fn wing(art: &mut Artwork) {
    let [ink, _, _, detail] = art.colors;
    art.path(
        ink,
        "M-9 1C-30-8-23-34-49-40C-71-45-89-54-95-69
        C-99-53-92-42-74-32C-90-36-100-44-106-54
        Q-106-30-78-20Q-96-22-109-34Q-106-12-78-8
        Q-98-6-108-14Q-101 4-76 4Q-95 11-104 6
        Q-92 23-71 15Q-82 26-95 26Q-78 37-62 25
        Q-69 37-81 41Q-63 47-51 32Q-54 44-63 51
        Q-44 51-35 26L-25 10L-17 20Z",
    );
    art.path(
        detail,
        "M-21 7Q-36-6-41-22C-46-36-63-29-80-43
        C-66-22-51-34-44-16Q-37 2-21 7ZM-44-9L-75-24Q-58-9-44-9Z
        M-45-3L-76-12Q-57 0-45-3ZM-46 3L-74 1Q-58 8-46 3Z
        M-44 9L-69 13Q-54 17-44 9ZM-41 14L-60 24Q-47 23-41 14Z
        M-36 17L-49 34Q-38 29-36 17Z",
    );
}

fn head(art: &mut Artwork) {
    let [ink, accent, highlight, detail] = art.colors;
    art.path(
        ink,
        "M-1 1Q-5-18-21-34Q-29-43-19-48L-27-49L-18-53
        Q-32-64-47-55L-45-63Q-33-68-32-72Q-22-76-12-70
        L-1-74L-8-64L-2-65L-10-55L-5-55L-11-47Q-12-37 8-26L17-5Z",
    );
    art.path(accent, "M-34-69Q-53-72-52-54Q-48-63-34-61L-29-65Z");
    art.path(accent, "M-30-57Q-41-49-54-55Q-48-46-30-53Z");
    art.path(highlight, "M-32-69L-18-67Q-29-61-32-69Z");
    art.circle(detail, -27, -67, 2);
}

fn talon(art: &mut Artwork, held: &str) {
    let [ink, accent, _, _] = art.colors;
    art.path(
        ink,
        "M-9 12Q-28 11-31 28L-40 36L-32 36L-39 45L-24 41L-21 47L-8 29Z",
    );
    if held != "empty" {
        art.group("device", "translate(-48 61) rotate(-55)", |art| {
            device(art, held)
        });
    }
    art.path(
        accent,
        "M-27 37L-41 56L-55 53Q-62 53-60 62Q-57 56-53 58L-46 60
        L-56 63Q-61 65-56 71Q-56 67-51 67L-41 64L-44 72Q-44 77-38 77
        L-37 68Q-35 58-29 68Q-24 57-34 57L-20 40Z",
    );
}

fn device(art: &mut Artwork, held: &str) {
    let [ink, accent, highlight, detail] = art.colors;
    match held {
        "sword" => {
            art.path(highlight, "M-6-13V-58L0-70L6-58V-13Z");
            art.path(detail, "M0-13V-66L5-57V-13Z");
            art.line(ink, 5, "M0-12V22M-15-14H15");
            art.circle(ink, 0, 22, 5);
        }
        "orb" => {
            art.group("orb", "translate(-15 -27) rotate(55)", |art| {
                art.circle(ink, 0, 0, 20);
                art.circle(accent, 0, 0, 16);
                art.line(highlight, 4, "M-17 2H17M0 2V-31M-6-25H6");
            });
        }
        _ => {
            art.line(ink, 5, "M0-42V26");
            art.circle(accent, 0, -46, 11);
            art.path(highlight, "M0-65L5-47L0-35L-5-47Z");
            art.circle(accent, 0, 26, 5);
        }
    }
}

fn tail(art: &mut Artwork) {
    art.path(
        art.colors[0],
        "M-13-14Q-29-3-17 27Q-4 46-19 60Q-29 66-28 53Q-40 69-24 74
        L-34 79Q-19 84-10 67L-16 87L-6 82L0 96L6 82L16 87L10 67
        Q19 84 34 79L24 74Q40 69 28 53Q29 66 19 60Q4 46 17 27Q29-3 13-14Z",
    );
}
