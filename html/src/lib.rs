//! Mesin HTML Ruztpi Browser sebagai pustaka: urai HTML dan CSS dasar, tata, lalu gambar ke kanvas 0xRRGGBB.
//!
//! Pustaka ini tidak pernah mengakses jaringan dan tidak menjalankan skrip. Aplikasi yang memutuskan gambar mana
//! yang diisi. Untuk menampilkan dokumen (email, bantuan), pakai [`View`].

pub mod css;
pub mod dom;
pub mod font;
pub mod gfx;
pub mod image;
pub mod layout;
pub mod paint;
pub mod tree;
mod view;

pub use dom::ImgRef;
pub use font::Fonts;
pub use gfx::{Fb, Image};
pub use view::{Options, View};
