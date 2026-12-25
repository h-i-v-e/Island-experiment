use super::Artwork;

pub(super) fn star(art: &mut Artwork, points: &str) {
    let d = match points {
        "4" => "M0-97L19-21L87 0L19 21L0 97L-19 21L-87 0L-19-21Z",
        "6" => "M0-95L25-43H82L50 0L82 43H25L0 95L-25 43H-82L-50 0L-82-43H-25Z",
        "8" => {
            "M0-97L15-39L67-67L39-15L97 0L39 15L67 67L15 39L0 97L-15 39L-67 67L-39 15L-97 0L-39-15L-67-67L-15-39Z"
        }
        _ => "M0-94L24-24L96-24L38 19L59 88L0 46L-59 88L-38 19L-96-24L-24-24Z",
    };
    art.path(art.colors[0], d);
}

pub(super) fn sun(art: &mut Artwork, rays: &str) {
    let ink = art.colors[0];
    if rays == "none" {
        art.circle(ink, 0, 0, 90);
        return;
    }
    for rotation in ["", "rotate(90)", "rotate(180)", "rotate(270)"] {
        art.group("rays", rotation, |art| {
            art.path(ink, "M-9-51L0-97L9-51ZM30-43L68-68L43-30Z");
            let d = if rays == "flaming" {
                "M12-51Q13-64 29-71Q35-75 34-85Q43-74 32-63Q27-58 27-45Z
                 M43-30Q57-38 71-32Q81-29 87-36Q85-22 70-23Q58-24 50-16Z"
            } else {
                "M12-51L35-84L27-45ZM43-30L84-35L50-16Z"
            };
            art.path(ink, d);
        });
    }
    art.circle(ink, 0, 0, 47);
}

pub(super) fn crescent(art: &mut Artwork, companion: &str) {
    let [ink, accent, _, _] = art.colors;
    let offset = if companion == "none" {
        "translate(24 0)"
    } else {
        "translate(4 0)"
    };
    art.group("moon", offset, |art| {
        art.path(ink, "M52-78A96 96 0 1 0 52 78A81 81 0 0 1 52-78Z");
    });
    if companion != "none" {
        art.group("companion", "translate(52 0) scale(.45)", |art| {
            art.recolor([accent; 4], |art| {
                if companion == "star" {
                    star(art, "5");
                } else {
                    sun(art, "straight");
                }
            });
        });
    }
}

pub(super) fn compass(art: &mut Artwork) {
    let [ink, accent, highlight, detail] = art.colors;
    art.path(
        ink,
        "M0-69A69 69 0 1 1 0 69A69 69 0 1 1 0-69Z
        M0-61A61 61 0 1 1 0 61A61 61 0 1 1 0-61Z",
    );
    for rotation in ["", "rotate(90)", "rotate(180)", "rotate(270)"] {
        art.group("wind", rotation, |art| {
            art.path(ink, "M0 0L-20-6L-54-54L-6-20Z");
            art.path(accent, "M0 0L-54-54L-6-20Z");
        });
    }
    for rotation in ["", "rotate(90)", "rotate(180)", "rotate(270)"] {
        art.group("point", rotation, |art| {
            art.path(ink, "M0 0L-17-17L0-98L17-17Z");
            art.path(detail, "M0 0V-82L13-18Z");
        });
    }
    art.circle(ink, 0, 0, 16);
    art.circle(accent, 0, 0, 12);
    art.circle(highlight, 0, 0, 6);
}

pub(super) fn fleur(art: &mut Artwork) {
    let [ink, accent, _, _] = art.colors;
    art.mirrored(|art| {
        art.path(
            ink,
            "M-18 21C-25-17-61-17-54 14Q-92 7-83-28
            C-71-69-24-57-12 3L-10 21Z
            M-12 33Q-22 69-55 48Q-25 50-21 33Z",
        );
    });
    art.path(
        ink,
        "M0-96C-58-31-17-24-7 21H7C17-24 58-31 0-96Z
        M-8 33L-18 64L0 95L18 64L8 33Z",
    );
    art.path(ink, "M-33 16H33V38H-33Z");
    art.path(accent, "M-29 21H29V33H-29Z");
}

pub(super) fn rose(art: &mut Artwork) {
    let [ink, accent, highlight, detail] = art.colors;
    for rotation in [
        "",
        "rotate(72)",
        "rotate(144)",
        "rotate(216)",
        "rotate(288)",
    ] {
        art.group("petal", rotation, |art| {
            art.path(accent, "M17-42Q29-67 55-75Q51-51 34-36Z");
            art.path(
                ink,
                "M0-12Q-54-32-33-78Q-21-98 0-85Q21-98 33-78Q54-32 0-12Z",
            );
            art.path(detail, "M-25-66Q-29-38 0-25Q-39-40-25-66Z");
            art.path(highlight, "M-14-34L0-68L14-34L0-19Z");
        });
    }
    art.circle(detail, 0, 0, 26);
    art.circle(accent, 0, 0, 21);
    art.circle(highlight, 0, 0, 10);
}

pub(super) fn oak(art: &mut Artwork) {
    let [ink, accent, _, _] = art.colors;
    art.mirrored(|art| {
        art.path(
            ink,
            "M2-90Q-33-107-38-78Q-68-81-63-52Q-101-49-84-19Q-102 1-77 14
            Q-68 38-41 23L-60 5L-28 10L-55-29L-13-4L-27-55L2-25Z",
        );
        art.path(
            ink,
            "M0-6L-54-25L-28-8L-73-4L-32 3L-7 26Q-9 66-67 70L-36 78L-42 89
            L-17 81L-2 94L0 90Z",
        );
        art.line(ink, 4, "M-42 14Q-43 28-55 32");
        art.path(accent, "M-65 32Q-42 20-32 29Q-37 47-62 54L-78 43Z");
    });
    art.path(ink, "M-6-73L-7 69L0 95L7 69L6-73Z");
}
