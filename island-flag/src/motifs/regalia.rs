use super::{Artwork, symbols};

pub(super) fn anchor(art: &mut Artwork) {
    let [ink, accent, _, _] = art.colors;
    art.path(
        ink,
        "M0-96A24 24 0 1 0 0-48A24 24 0 1 0 0-96Z
        M0-84A12 12 0 1 0 0-60A12 12 0 1 0 0-84Z",
    );
    art.path(
        ink,
        "M-9-52H9L12 57Q48 54 65 18L43 20L83-18L90 38
        L76 27Q66 68 14 79L0 96L-14 79Q-66 68-76 27L-90 38L-83-18L-43 20
        L-65 18Q-48 54-12 57Z",
    );
    art.path(ink, "M-52-43H52V-25H-52Z");
    art.path(accent, "M-42-43H-34V-25H-42ZM34-43H42V-25H34Z");
}

pub(super) fn ship(art: &mut Artwork, sail: &str) {
    let [ink, accent, highlight, detail] = art.colors;
    art.group("spars", "", |art| {
        art.line(
            ink,
            5,
            "M0 51V-90M-55 45V-53M56 43V-46M-70 47L-95 24M-41-52H34",
        );
        art.path(accent, "M-2-90Q17-98 46-83Q30-84-2-72Z");
    });
    art.group("canvas", "", |art| {
        art.path(
            ink,
            "M-39-47H33Q52-10 33 27Q-3 16-39 27Q-24-10-39-47Z
            M-62-47L-90 25L-62 19ZM-49-36Q-38-15-48 21H-51V-36Z
            M61-36L87 22L61 18ZM49-35Q42-8 49 23H52V-35Z",
        );
        match sail {
            "cross" => art.path(accent, "M-6-36H8V-19H25V-6H8V11H-6V-6H-23V-19H-6Z"),
            "star" => art.group("star", "translate(1 -12) scale(.25)", |art| {
                art.recolor([accent; 4], |art| symbols::star(art, "5"));
            }),
            _ => (),
        }
    });
    art.group("hull", "", |art| {
        art.path(ink, "M-91 33Q-6 55 68 32V24H91L78 61Q39 79-57 69Z");
        art.path(detail, "M-65 46Q-6 62 74 41L70 48Q-6 68-58 53Z");
        for x in [-34, -15, 4, 23, 42] {
            art.circle(accent, x, 62, 3);
        }
        art.path(
            highlight,
            "M-95 86Q-74 71-47 80T0 80T47 80T95 80
            Q74 95 47 87T0 87T-47 87T-95 86Z",
        );
    });
}

pub(super) fn trident(art: &mut Artwork) {
    let [ink, accent, _, _] = art.colors;
    art.path(
        ink,
        "M0-97L23-51L8-57V5Q52 2 55-32L44-29L65-74L81-27L68-33
        Q66 19 9 29L12 80L0 97L-12 80L-9 29Q-66 19-68-33L-81-27L-65-74
        L-44-29L-55-32Q-52 2-8 5V-57L-23-51Z",
    );
    art.path(accent, "M-16 31H16V40H-16ZM-16 45H16V53H-16Z");
}

pub(super) fn tower(art: &mut Artwork, pennant: &str) {
    let [ink, accent, _, detail] = art.colors;
    let flying = pennant == "flying";
    let fit = if flying {
        "translate(0 22) scale(.91)"
    } else {
        "translate(0 -5) scale(1.16)"
    };
    art.group("keep", fit, |art| {
        art.path(ink, "M-81 79V60H-68V44H-56L-44-36H-55V-69H-34V-54H-11V-69H11V-54H34V-69H55V-36H44L56 44H68V60H81V79Z
            M-18 79V40A18 18 0 0 1 18 40V79ZM-8-3V-16A8 8 0 0 1 8-16V-3Z");
        art.line(detail, 4, "M-43-31H43M-53 49H-25M25 49H53");
        if flying {
            art.path(accent, "M-3-69V-124Q19-136 54-115Q34-116 3-94V-69Z");
        }
    });
}

pub(super) fn key(art: &mut Artwork) {
    let [ink, accent, _, _] = art.colors;
    art.path(ink, "M-10-14H10V38H55V56H44V70H56V88H10V96H-10Z");
    art.path(
        ink,
        "M0-97Q31-96 33-79C64-82 68-40 38-39Q42-14 0-10Q-42-14-38-39
        C-68-40-64-82-33-79Q-31-96 0-97Z
        M0-84L-13-65L-33-59L-13-52L0-31L13-52L33-59L13-65Z",
    );
    art.path(accent, "M-21-15H21V-4H-21ZM-17 1H17V8H-17Z");
}

pub(super) fn crown(art: &mut Artwork, style: &str) {
    let [ink, accent, highlight, detail] = art.colors;
    let royal = style == "royal";
    let fit = if royal {
        "translate(0 15)"
    } else {
        "translate(0 -7)"
    };
    art.group("band", fit, |art| {
        if royal {
            art.line(
                ink,
                8,
                "M-75 4C-99-52-54-82 0-57C54-82 99-52 75 4M0-58V-88M-11-78H11",
            );
            art.path(accent, "M-65 13C-91-50-38-68 0-45C38-68 91-50 65 13Z");
            art.line(ink, 9, "M0-54Q-21-37 0-3Q21-37 0-54Z");
        }
        art.path(
            ink,
            "M-73 63L-94-23L-54 3L-43-36L-17 1L0-42L17 1L43-36L54 3L94-23L73 63Z",
        );
        art.path(detail, "M-75 31Q0 18 75 31L73 37Q0 25-73 37Z");
        art.path(accent, "M-13 14L0-4L13 14L0 23Z");
        for x in [-58, -30, 0, 30, 58] {
            art.circle(
                if x == 0 { accent } else { highlight },
                x,
                if x == 0 { 46 } else { 48 },
                6,
            );
        }
    });
}

pub(super) fn shield(art: &mut Artwork, charge: &str) {
    let [ink, accent, highlight, detail] = art.colors;
    art.path(ink, "M-84-84H84V-9Q84 58 0 97Q-84 58-84-9Z");
    art.path(accent, "M-73-73H73V-9Q73 52 0 84Q-73 52-73-9Z");
    art.group("charge", "translate(0 -6) scale(.57)", |art| {
        art.recolor([highlight, ink, accent, detail], |art| match charge {
            "anchor" => anchor(art),
            "fleur" => symbols::fleur(art),
            "star" => symbols::star(art, "5"),
            "cross" => art.path(highlight, "M-20-90H20V-34H79V6H20V88H-20V6H-79V-34H-20Z"),
            _ => (),
        });
    });
}
