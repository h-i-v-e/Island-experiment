use super::{Artwork, regalia};

pub(super) fn moth(art: &mut Artwork) {
    let [ink, accent, highlight, detail] = art.colors;
    art.mirrored(|art| {
        art.path(ink, "M-5-14Q-25-58-91-68C-85-45-97-17-67-4Q-48 5-9 4Z");
        art.path(
            ink,
            "M-8 8Q-39 10-62 0Q-73 25-49 38C-37 46-42 68-57 83
            Q-31 76-28 51Q-25 34-15 27L-7 19Z",
        );
        art.path(
            detail,
            "M-84-60Q-48-49-18-18Q-54-42-84-60ZM-20-6Q-55-5-78-25Q-68-5-20-6Z
            M-46 29Q-31 31-18 16Q-28 36-46 29Z",
        );
        art.path(highlight, "M-81-49Q-77-17-43-24Q-75-6-81-49Z");
        art.path(detail, "M-61-37L-52-29L-61-22L-70-29Z");
        art.path(highlight, "M-61-35L-56-29L-61-24L-66-29Z");
        art.circle(detail, -43, 17, 9);
        art.path(
            highlight,
            "M-43 10L-41 15L-36 17L-41 19L-43 24L-45 19L-50 17L-45 15Z",
        );
        art.path(detail, "M-36 41Q-34 62-49 75Q-39 62-36 41Z");
        art.line(ink, 3, "M-3-25Q-6-43-27-52");
        art.circle(highlight, -27, -52, 4);
    });
    let body = "M0-32Q15-23 9-3Q11 19 0 45Q-11 19-9-3Q-15-23 0-32Z";
    art.path(highlight, body);
    art.line(detail, 3, body);
    art.path(accent, "M-7 3L0 7L7 3L0 12ZM-5 15L0 18L5 15L0 23Z");
    art.path(highlight, "M0-87L5-68L18-63L5-58L0-40L-5-58L-18-63L-5-68Z");
}

pub(super) fn lion(art: &mut Artwork, crown: &str) {
    let crowned = crown == "ducal";
    let fit = if crowned {
        "translate(0 9) scale(.94)"
    } else {
        ""
    };
    art.group("rampant", fit, |art| {
        let [ink, accent, highlight, detail] = art.colors;
        art.group("tail", "", |art| {
            art.line(
                ink,
                9,
                "M28 25C117 17 29-73 78-67C105-63 90-21 55-36C21-51 43-78 50-79",
            );
            art.path(
                ink,
                "M44-69Q17-78 40-95Q34-86 47-87Q67-89 74-76Q62-85 52-72Z",
            );
        });
        art.group("paws", "", lion_legs);
        art.path(
            ink,
            "M-27-40C-35 6 4 3 1 37L28 45L49 35Q53 17 31 7Q13-1 17-32Z",
        );
        art.path(detail, "M4 32Q-2 9 25 13Q3 17 8 32Z");
        art.group("mane", "", |art| {
            art.path(
                ink,
                "M-36-72Q-20-88-9-79Q0-89 8-80L7-75Q25-73 31-52L21-58
                Q37-42 29-24L22-32Q29-11 13-3L14-17L-2-5L-3-18Q-31-2-38-14
                Q-28-23-33-37L-40-48Z",
            );
            art.path(
                detail,
                "M3-68Q19-60 13-40Q12-58 3-68ZM-8-47Q2-35-9-21Q-2-33-8-47Z
                M17-36Q25-25 16-16Q21-23 17-36Z",
            );
        });
        art.group("head", "", |art| {
            art.path(
                ink,
                "M-15-71L-43-72L-47-63L-63-60L-60-47L-44-48L-35-43L-55-39
                L-50-32L-25-37L-18-51L-8-56Z",
            );
            art.path(
                detail,
                "M-63-60L-53-61L-61-54ZM-46-48Q-27-50-26-59Q-25-47-35-43Z",
            );
            art.path(highlight, "M-43-65L-29-67Q-34-58-43-65Z");
            art.path(
                accent,
                "M-38-45Q-62-45-72-40Q-77-39-75-48Q-84-41-75-35Q-70-32-60-39Z",
            );
            art.circle(detail, -36, -64, 2);
        });
        if crowned {
            art.group("crown", "translate(-17 -91) rotate(-8) scale(.22)", |art| {
                art.recolor([accent, ink, highlight, detail], |art| {
                    regalia::crown(art, "ducal")
                });
            });
        }
    });
}

fn lion_legs(art: &mut Artwork) {
    let [ink, accent, _, _] = art.colors;
    art.path(
        ink,
        "M-21-27L-49-13L-73-27L-70-36L-78-29Q-90-38-94-29L-87-23
        L-95-19L-90-14L-81-15L-74-5L-74-12L-52 4L-23-3Z",
    );
    art.path(
        ink,
        "M-25-10L-61 15L-79 8Q-91 5-91 13L-84 17L-94 23L-83 27
        L-76 26L-77 35L-66 28L-57 29L-5 4Z",
    );
    art.path(
        ink,
        "M18 23Q-12 20-42 42L-37 58L-56 75Q-81 66-78 84L-61 87
        L-48 86L-24 70L-20 74L-15 62L-22 52Q-4 55 17 42Z",
    );
    art.path(
        ink,
        "M35 17Q58 21 69 51L57 47L52 68L71 83Q70 91 51 88
        L31 88Q22 79 41 75L31 66L30 43L13 39Z",
    );
    art.path(
        accent,
        "M-89-23L-99-27L-94-19ZM-85 14L-97 9L-91 19ZM-72 78L-85 81L-75 85ZM36 78L24 84L35 84Z",
    );
}

pub(super) fn serpent(art: &mut Artwork) {
    let [ink, accent, highlight, detail] = art.colors;
    art.group("fins", "", |art| {
        art.path(
            accent,
            "M-8-62L27-87L22-64L47-74L40-51L63-54L48-31L65-27L42-8L18-3Z",
        );
        art.path(accent, "M-48 10L-57-7L-68 12L-81 5L-79 23L-94 22L-78 48Z");
    });
    art.group("coil", "", |art| {
        art.path(
            ink,
            "M-30-58C23-101 80-31 17 5C-20 26-59 21-54 47
            C-49 76 28 68 53 39Q74 17 69-9Q60-26 70-39Q71-29 81-24Q89-31 96-30
            Q95-8 81-4C100 62 34 99-37 90C-107 81-106 12-39-6
            C-9-14 22-22 8-40Q-1-55-25-44Z",
        );
        art.path(
            highlight,
            "M1-53C55-37 7-5-32 3C-79 13-92 46-66 69
            C-85 32-55 21-26 14C30 2 67-42 1-53Z",
        );
        art.path(detail, "M-42 73Q44 86 73 29Q55 87-42 73Z");
        art.path(
            ink,
            "M-15 25Q19 18 47-5Q27 26 48 43C15 26 3 56-21 42Q-1 40-15 25Z",
        );
        art.path(accent, "M-2 29L34 8L13 30L32 33L1 38Z");
    });
    art.group("head", "", |art| {
        art.path(
            ink,
            "M-5-62Q-17-88-37-95L-31-77L-57-88L-48-69L-62-58L-85-54L-78-38
            L-62-42L-40-34L-65-29L-55-19Q-27-29-18-40L-3-42Z",
        );
        art.path(detail, "M-83-53L-71-51L-81-47ZM-63-58L-29-65Q-43-45-63-58Z");
        art.path(
            highlight,
            "M-56-57L-38-60Q-45-51-56-57ZM-70-40L-64-42L-66-33Z",
        );
        art.path(
            accent,
            "M-42-35Q-73-38-87-27L-96-34L-91-23L-98-17L-85-20Q-66-34-42-35Z",
        );
    });
}
