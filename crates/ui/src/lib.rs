//! What the door and the companion app share, so that both are Booty: the look in `slint/`, the pictures in `assets/`,
//! and here the measuring of lettering, springs, and loading of pictures.
//!
//! A program's `build.rs` names `slint/` as the library `booty`, and its screens then begin with
//! `import { Theme } from "@booty/theme.slint";`. Slint makes its types anew in each program, so each also says
//! `booty_ui::connect_lettering!` once to let those screens measure.

pub mod ink;
pub mod motion;
pub mod pictures;

/// Makes `fn connect_lettering(Rc<ink::Ink>, &Ink)`, for the Slint types named.
#[macro_export]
macro_rules! connect_lettering {
    ($ink:ty, $face:ty, $fit:ty) => {
        fn connect_lettering(ink: std::rc::Rc<$crate::ink::Ink>, to: &$ink) {
            use $crate::ink::Face as Cut;
            type Shown = $face;
            const FACES: [(Shown, Cut); 10] = [
                (Shown::Poster, Cut::Poster),
                (Shown::Poster75, Cut::Poster75),
                (Shown::Poster88, Cut::Poster88),
                (Shown::Poster100, Cut::Poster100),
                (Shown::Poster112, Cut::Poster112),
                (Shown::Wide, Cut::Wide),
                (Shown::Second, Cut::Second),
                (Shown::Label, Cut::Label),
                (Shown::Detail, Cut::Detail),
                (Shown::Body, Cut::Body),
            ];
            let measured = |face: Shown| FACES.iter().find(|(s, _)| *s == face).map_or(Cut::Body, |(_, m)| *m);
            let shown = |face: Cut| FACES.iter().find(|(_, m)| *m == face).map_or(Shown::Body, |(s, _)| *s);
            let lines = |lines: Vec<String>| {
                let lines: Vec<slint::SharedString> = lines.into_iter().map(Into::into).collect();
                slint::ModelRc::new(slint::VecModel::from(lines))
            };
            let known = ink.clone();
            to.on_width(move |text, face| known.of(&text, measured(face)).width);
            let known = ink.clone();
            to.on_left(move |text, face| known.of(&text, measured(face)).left);
            let known = ink.clone();
            to.on_fit(move |text, width, most| {
                let fit = known.fit(&text, width, most);
                type Set = $fit;
                Set { face: shown(fit.face), size: fit.size }
            });
            let known = ink.clone();
            to.on_wrap(move |text, width, size| lines(known.wrap(&text, width, size)));
            to.on_name_lines(move |name| lines(ink.name_lines(&name)));
        }
    };
}
