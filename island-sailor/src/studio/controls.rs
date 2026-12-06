//! Native studio controls for browsing reproducible sailors.

use super::{CameraDistance, View, ViewState};
use bevy::prelude::*;
use island_sailor::runtime::SailorLod;

const PANEL: Color = Color::srgba(0.055, 0.095, 0.12, 0.97);
const SURFACE: Color = Color::srgb(0.12, 0.18, 0.21);
const HOVER: Color = Color::srgb(0.21, 0.29, 0.31);
const SELECTED: Color = Color::srgb(0.29, 0.25, 0.17);
const BRASS: Color = Color::srgb(0.77, 0.65, 0.43);
const IVORY: Color = Color::srgb(0.95, 0.93, 0.87);
const MUTED: Color = Color::srgb(0.73, 0.78, 0.77);

#[derive(Component)]
struct IdentityLabel;

#[derive(Component)]
struct LodLabel;

#[derive(Component)]
struct OrbitHint;

#[derive(Component, Clone, Copy)]
enum Action {
    Previous,
    Next,
    Reroll,
    Show(View),
    CycleLod,
}

impl Action {
    fn apply(self, state: &mut ViewState) {
        match self {
            Self::Previous => state.id = state.id.wrapping_sub(1),
            Self::Next => state.id = state.id.wrapping_add(1),
            Self::Reroll => state.reroll_seed(),
            Self::Show(view) => state.mode = view,
            Self::CycleLod => {
                state.lod = match state.lod {
                    SailorLod::Auto => SailorLod::Near,
                    SailorLod::Near => SailorLod::Far,
                    SailorLod::Far => SailorLod::Auto,
                };
            }
        }
    }
}

pub(super) fn install(app: &mut App) {
    app.add_systems(Startup, toolbar)
        .add_systems(
            Update,
            (
                apply_inputs,
                update_identity,
                update_lod_label,
                update_button_colours,
            )
                .chain(),
        )
        .add_systems(PostUpdate, update_distance);
}

fn toolbar(mut commands: Commands) {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: px(16),
                left: px(16),
                right: px(16),
                padding: UiRect::axes(px(16), px(10)),
                border: UiRect::top(px(2)),
                border_radius: BorderRadius::all(px(5)),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(18),
                row_gap: px(8),
                ..default()
            },
            BackgroundColor(PANEL),
            BorderColor::all(BRASS),
        ))
        .with_children(|bar| {
            bar.spawn((
                IdentityLabel,
                Text::default(),
                TextFont::from_font_size(14.0),
                TextColor(IVORY),
            ));
            bar.spawn(button_row()).with_children(|buttons| {
                button(buttons, Action::Previous, "Previous");
                button(buttons, Action::Next, "Next");
                button(buttons, Action::Reroll, "Reroll seed");
            });
            bar.spawn(button_row()).with_children(|buttons| {
                button(buttons, Action::Show(View::Face), "Face");
                button(buttons, Action::Show(View::Figure), "Figure");
                button(buttons, Action::Show(View::Crew), "Crew");
                button(buttons, Action::CycleLod, "LOD  Auto");
            });
            bar.spawn((
                OrbitHint,
                Text::default(),
                TextFont::from_font_size(12.0),
                TextColor(MUTED),
            ));
        });
}

fn button_row() -> Node {
    Node {
        column_gap: px(4),
        ..default()
    }
}

fn button(parent: &mut ChildSpawnerCommands, action: Action, label: &'static str) {
    parent
        .spawn((
            action,
            Button,
            Node {
                padding: UiRect::axes(px(12), px(7)),
                border: UiRect::bottom(px(2)),
                border_radius: BorderRadius::all(px(3)),
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(SURFACE),
            BorderColor::all(SURFACE),
        ))
        .with_children(|button| {
            let mut text = button.spawn((
                Text::new(label),
                TextFont::from_font_size(14.0),
                TextColor(IVORY),
            ));
            if matches!(action, Action::CycleLod) {
                text.insert(LodLabel);
            }
        });
}

fn apply_inputs(
    keys: Res<ButtonInput<KeyCode>>,
    clicked: Query<(&Interaction, &Action), Changed<Interaction>>,
    mut state: ResMut<ViewState>,
) {
    for (interaction, action) in &clicked {
        if *interaction == Interaction::Pressed {
            action.apply(&mut state);
        }
    }

    for (key, action) in [
        (KeyCode::ArrowLeft, Action::Previous),
        (KeyCode::ArrowRight, Action::Next),
        (KeyCode::KeyR, Action::Reroll),
        (KeyCode::KeyL, Action::CycleLod),
        (KeyCode::Digit1, Action::Show(View::Face)),
        (KeyCode::Digit2, Action::Show(View::Figure)),
        (KeyCode::Digit3, Action::Show(View::Crew)),
    ] {
        if keys.just_pressed(key) {
            action.apply(&mut state);
        }
    }
    if keys.just_pressed(KeyCode::KeyC) {
        state.mode = if state.mode == View::Crew {
            View::Face
        } else {
            View::Crew
        };
    }
    if keys.just_pressed(KeyCode::KeyF) {
        state.mode = if state.mode == View::Face {
            View::Figure
        } else {
            View::Face
        };
    }
}

fn update_lod_label(state: Res<ViewState>, mut label: Single<&mut Text, With<LodLabel>>) {
    if state.is_changed() {
        let caption = match state.lod {
            SailorLod::Auto => "LOD  Auto",
            SailorLod::Near => "LOD  Near",
            SailorLod::Far => "LOD  Far",
        };
        label.0.clear();
        label.0.push_str(caption);
    }
}

fn update_distance(distance: Res<CameraDistance>, mut label: Single<&mut Text, With<OrbitHint>>) {
    if distance.is_changed() {
        **label = Text::new(format!(
            "Camera  {:.2} m\nRight-drag to orbit · Scroll to zoom",
            distance.0
        ));
    }
}

fn update_identity(state: Res<ViewState>, mut label: Single<&mut Text, With<IdentityLabel>>) {
    if state.is_changed() {
        let id = state.id;
        let seed = state.world_seed;
        let text = if state.mode == View::Crew {
            let last = id.wrapping_add(u64::try_from(state.count() - 1).unwrap_or(0));
            format!("Crew  #{id} – #{last}\nWorld seed  {seed}")
        } else {
            format!("Sailor  #{id}\nWorld seed  {seed}")
        };
        **label = Text::new(text);
    }
}

fn update_button_colours(
    state: Res<ViewState>,
    mut buttons: Query<(
        &Action,
        Ref<Interaction>,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
) {
    for (action, interaction, mut fill, mut border) in &mut buttons {
        if !state.is_changed() && !interaction.is_changed() {
            continue;
        }
        let selected = matches!(action, Action::Show(view) if *view == state.mode);
        let colour = match *interaction {
            Interaction::Pressed => SELECTED,
            Interaction::Hovered => HOVER,
            Interaction::None if selected => SELECTED,
            Interaction::None => SURFACE,
        };
        fill.0 = colour;
        *border = BorderColor::all(if selected { BRASS } else { colour });
    }
}
