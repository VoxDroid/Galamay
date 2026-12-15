# Third-party licences

This file is generated. Do not edit it by hand: run `node scripts/third-party-licenses.ts` from the repository root (see CONTRIBUTING.md). `node scripts/third-party-licenses.ts --check` fails when the file is out of date with `Cargo.lock`, `pnpm-lock.yaml` and the installed packages.

Galamay itself is MIT OR Apache-2.0. The libraries below are used under their own licences. Accepted without a decision: MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-DFS-2016, Unicode-3.0, MPL-2.0 and CC0-1.0. For a package with a choice of licences (`A OR B`), one accepted choice is enough.

## Needs a decision

These are not on the list of accepted licences. "Where" says whether the package ships to users or is only used to build or test.

| Name | Version | Licence | Where | Why |
| --- | --- | --- | --- | --- |
| clipboard-win | 5.5.0 | BSL-1.0 | Rust, ships in the programs | The Boost licence is permissive (a notice is needed only in source copies) but not on the list. Confirm it and add it to the list. |
| error-code | 3.4.0 | BSL-1.0 | Rust, ships in the programs | The Boost licence is permissive (a notice is needed only in source copies) but not on the list. Confirm it and add it to the list. |
| webpki-root-certs | 1.0.12 | CDLA-Permissive-2.0 | Rust, ships in the programs | A permissive licence for data (root certificates), not on the list. It asks to keep the licence text with redistributed data. Confirm it. |
| webpki-roots | 1.0.12 | CDLA-Permissive-2.0 | Rust, ships in the programs | A permissive licence for data (root certificates), not on the list. It asks to keep the licence text with redistributed data. Confirm it. |
| @isaacs/nonrecursive-glob-match | 1.1.0 | BlueOak-1.0.0 | JavaScript, development tool | Permissive, not on the list. Confirm it. |
| @promptbook/utils | 0.69.5 | CC-BY-4.0 | JavaScript, development tool | Needs attribution wherever it is shown. Decide how to credit it. |
| css-value | 0.0.1 |  | JavaScript, development tool | Not on the list of accepted licences (no licence stated). Read its terms and decide. |
| glob | 14.0.8 | BlueOak-1.0.0 | JavaScript, development tool | Permissive, not on the list. Confirm it. |
| lru-cache | 11.5.4 | BlueOak-1.0.0 | JavaScript, development tool | Permissive, not on the list. Confirm it. |
| minimatch | 10.2.6 | BlueOak-1.0.0 | JavaScript, development tool | Permissive, not on the list. Confirm it. |
| minimatch | 11.0.11 | BlueOak-1.0.0 | JavaScript, development tool | Permissive, not on the list. Confirm it. |
| minipass | 7.1.3 | BlueOak-1.0.0 | JavaScript, development tool | Permissive, not on the list. Confirm it. |
| path-scurry | 3.0.3 | BlueOak-1.0.0 | JavaScript, development tool | Permissive, not on the list. Confirm it. |
| atkinson-hyperlegible-mono, atkinson-hyperlegible-next, fraunces | bundled in the desktop app | OFL-1.1 | Font, desktop app | The SIL Open Font License covers the bundled fonts. Allowed to bundle and redistribute with the app if the copyright and licence text stay with the fonts (they do: OFL.txt beside each font); the fonts must not be sold on their own. None of the three fonts reserves a font name. |

## Accepted, with a note

MPL-2.0 is accepted. Its terms work per file: if a file of such a package is changed, that file stays under MPL-2.0 and its source must be offered with any program that includes it; files of Galamay that only use the package are not covered. Galamay does not change these packages. Used under MPL-2.0 (a package that also offers an accepted licence of the list is not shown):

| Name | Version | Licence | Where |
| --- | --- | --- | --- |
| cssparser | 0.38.0 | MPL-2.0 | Rust, ships in the programs |
| cssparser-macros | 0.7.1 | MPL-2.0 | Rust, ships in the programs |
| dtoa-short | 0.3.5 | MPL-2.0 | Rust, ships in the programs |
| option-ext | 0.2.0 | MPL-2.0 | Rust, ships in the programs |
| selectors | 0.41.0 | MPL-2.0 | Rust, ships in the programs |
| lightningcss | 1.33.0 | MPL-2.0 | JavaScript, development tool |

## Rust crates that ship in the programs (580)

Reached from the desktop app and the engine through normal dependencies, for any platform. Source: the crate's repository field, or its page on crates.io.

| Name | Version | Licence | Source |
| --- | --- | --- | --- |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | https://github.com/oyvindln/adler2 |
| aho-corasick | 1.1.5 | Unlicense OR MIT | https://github.com/BurntSushi/aho-corasick |
| alloc-no-stdlib | 3.0.0 | BSD-3-Clause | https://github.com/dropbox/rust-alloc-no-stdlib |
| alloc-stdlib | 0.3.0 | BSD-3-Clause | https://github.com/dropbox/rust-alloc-no-stdlib |
| android_system_properties | 0.1.7 | MIT OR Apache-2.0 | https://github.com/nical/android_system_properties |
| anyhow | 1.0.105 | MIT OR Apache-2.0 | https://github.com/dtolnay/anyhow |
| arbitrary | 1.5.0 | MIT OR Apache-2.0 | https://github.com/rust-fuzz/arbitrary/ |
| arboard | 3.7.0 | MIT OR Apache-2.0 | https://github.com/1Password/arboard |
| ashpd | 0.14.3 | MIT | https://github.com/bilelmoussaoui/ashpd |
| async-broadcast | 0.7.2 | MIT OR Apache-2.0 | https://github.com/smol-rs/async-broadcast |
| async-channel | 2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-channel |
| async-executor | 1.14.1 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-executor |
| async-io | 2.6.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-io |
| async-lock | 3.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-lock |
| async-process | 2.6.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-process |
| async-recursion | 1.2.0 | MIT OR Apache-2.0 | https://github.com/dcchut/async-recursion |
| async-signal | 0.2.15 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-signal |
| async-task | 4.8.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/async-task |
| async-trait | 0.1.92 | MIT OR Apache-2.0 | https://github.com/dtolnay/async-trait |
| atk | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| atk-sys | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | https://github.com/smol-rs/atomic-waker |
| base64 | 0.21.7 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 |
| base64 | 0.22.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 |
| base64 | 0.23.1 | MIT OR Apache-2.0 | https://github.com/marshallpierce/rust-base64 |
| bit-set | 0.11.1 | Apache-2.0 OR MIT | https://github.com/contain-rs/bit-vec |
| bit-vec | 0.10.2 | Apache-2.0 OR MIT | https://github.com/contain-rs/bit-vec |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | https://github.com/bitflags/bitflags |
| block-buffer | 0.12.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| block2 | 0.6.2 | MIT | https://github.com/madsmtm/objc2 |
| blocking | 1.7.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/blocking |
| brotli | 9.1.5 | BSD-3-Clause AND MIT | https://github.com/dropbox/rust-brotli |
| brotli-decompressor | 6.4.2 | BSD-3-Clause OR MIT | https://github.com/dropbox/rust-brotli-decompressor |
| bumpalo | 3.20.4 | MIT OR Apache-2.0 | https://github.com/fitzgen/bumpalo |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT | https://github.com/Lokathor/bytemuck |
| byteorder | 1.5.1 | Unlicense OR MIT | https://github.com/BurntSushi/byteorder |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | https://github.com/image-rs/byteorder-lite |
| bytes | 1.12.2 | MIT | https://github.com/tokio-rs/bytes |
| cairo-rs | 0.22.11 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| cairo-sys-rs | 0.22.9 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| camino | 1.2.6 | MIT OR Apache-2.0 | https://github.com/camino-rs/camino |
| cargo_metadata | 0.23.1 | MIT | https://github.com/oli-obk/cargo_metadata |
| cargo-platform | 0.3.0 | MIT OR Apache-2.0 | https://github.com/rust-lang/cargo |
| cesu8 | 1.1.0 | Apache-2.0 OR MIT | https://github.com/emk/cesu8-rs |
| cfb | 0.14.0 | MIT | https://github.com/mdsteele/rust-cfb |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/cfg-if |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/stream-ciphers |
| chrono | 0.4.45 | MIT OR Apache-2.0 | https://github.com/chronotope/chrono |
| clipboard-win | 5.5.0 | BSL-1.0 | https://github.com/DoumanAsh/clipboard-win |
| cmov | 0.5.4 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils |
| combine | 4.6.9 | MIT | https://github.com/Marwes/combine |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/concurrent-queue |
| const-oid | 0.10.3 | Apache-2.0 OR MIT | https://github.com/RustCrypto/formats |
| constant_time_eq | 0.6.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 | https://codeberg.org/cesarb/constant_time_eq |
| cookie | 0.18.3 | MIT OR Apache-2.0 | https://github.com/SergioBenitez/cookie-rs |
| cookie-factory | 0.3.3 | MIT | https://github.com/rust-bakery/cookie-factory |
| core-foundation | 0.10.1 | MIT OR Apache-2.0 | https://github.com/servo/core-foundation-rs |
| core-foundation | 0.9.4 | MIT OR Apache-2.0 | https://github.com/servo/core-foundation-rs |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 | https://github.com/servo/core-foundation-rs |
| core-graphics | 0.25.0 | MIT OR Apache-2.0 | https://github.com/servo/core-foundation-rs |
| core-graphics-types | 0.2.0 | MIT OR Apache-2.0 | https://github.com/servo/core-foundation-rs |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 | https://github.com/RustCrypto/utils |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | https://github.com/srijs/rust-crc32fast |
| crossbeam-channel | 0.5.17 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | https://github.com/crossbeam-rs/crossbeam |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| cssparser | 0.38.0 | MPL-2.0 | https://github.com/servo/rust-cssparser |
| cssparser-macros | 0.7.1 | MPL-2.0 | https://github.com/servo/rust-cssparser |
| ctor | 1.0.14 | Apache-2.0 OR MIT | https://github.com/mmastrac/linktime |
| ctutils | 0.4.2 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils |
| curve25519-dalek | 5.1.0 | BSD-3-Clause | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/curve25519-dalek |
| curve25519-dalek-derive | 0.1.1 | MIT OR Apache-2.0 | https://github.com/dalek-cryptography/curve25519-dalek |
| darling | 0.21.3 | MIT | https://github.com/TedDriggs/darling |
| darling_core | 0.21.3 | MIT | https://github.com/TedDriggs/darling |
| darling_macro | 0.21.3 | MIT | https://github.com/TedDriggs/darling |
| data-encoding | 2.11.1 | MIT | https://github.com/ia0/data-encoding |
| dbus | 0.9.12 | Apache-2.0 OR MIT | https://github.com/diwic/dbus-rs |
| deranged | 0.5.9 | MIT OR Apache-2.0 | https://github.com/jhpratt/deranged |
| derive_arbitrary | 1.5.0 | MIT OR Apache-2.0 | https://github.com/rust-fuzz/arbitrary |
| derive_more | 2.1.1 | MIT | https://github.com/JelteF/derive_more |
| derive_more-impl | 2.1.1 | MIT | https://github.com/JelteF/derive_more |
| digest | 0.11.3 | MIT OR Apache-2.0 | https://github.com/RustCrypto/traits |
| dirs | 7.0.0 | MIT OR Apache-2.0 | https://codeberg.org/dirs/dirs-rs |
| dirs-sys | 0.5.0 | MIT OR Apache-2.0 | https://github.com/dirs-dev/dirs-sys-rs |
| dispatch2 | 0.3.1 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 | https://github.com/yaahc/displaydoc |
| dlib | 0.5.3 | MIT | https://github.com/elinorbgr/dlib |
| dlopen2 | 0.8.2 | MIT | https://github.com/OpenByteDev/dlopen2 |
| dlopen2_derive | 0.4.3 | MIT | https://github.com/OpenByteDev/dlopen2 |
| dom_query | 0.30.0 | MIT | https://github.com/niklak/dom_query |
| downcast-rs | 1.2.1 | MIT OR Apache-2.0 | https://github.com/marcianx/downcast-rs |
| dpi | 0.1.2 | Apache-2.0 AND MIT | https://github.com/rust-windowing/winit |
| drm | 0.14.1 | MIT | https://github.com/Smithay/drm-rs |
| drm | 0.15.0 | MIT | https://github.com/Smithay/drm-rs |
| drm-ffi | 0.9.1 | MIT | https://github.com/Smithay/drm-rs |
| drm-fourcc | 2.2.0 | MIT | https://github.com/danielzfranklin/drm-fourcc-rs |
| drm-sys | 0.8.1 | MIT | https://github.com/Smithay/drm-rs |
| dtoa | 1.0.11 | MIT OR Apache-2.0 | https://github.com/dtolnay/dtoa |
| dtoa-short | 0.3.5 | MPL-2.0 | https://github.com/upsuper/dtoa-short |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | https://gitlab.com/kornelski/dunce |
| dyn-clone | 1.0.20 | MIT OR Apache-2.0 | https://github.com/dtolnay/dyn-clone |
| embed_plist | 1.2.2 | MIT OR Apache-2.0 | https://github.com/nvzqz/embed-plist-rs |
| endi | 1.1.1 | MIT | https://github.com/zeenix/endi |
| enumflags2 | 0.7.12 | MIT OR Apache-2.0 | https://github.com/meithecatte/enumflags2 |
| enumflags2_derive | 0.7.12 | MIT OR Apache-2.0 | https://github.com/meithecatte/enumflags2 |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/equivalent |
| erased-serde | 0.4.11 | MIT OR Apache-2.0 | https://github.com/dtolnay/erased-serde |
| errno | 0.3.15 | MIT OR Apache-2.0 | https://github.com/lambda-fairy/rust-errno |
| error-code | 3.4.0 | BSL-1.0 | https://github.com/DoumanAsh/error-code |
| event-listener | 5.4.2 | Apache-2.0 OR MIT | https://github.com/smol-rs/event-listener |
| event-listener-strategy | 0.5.4 | Apache-2.0 OR MIT | https://github.com/smol-rs/event-listener-strategy |
| fallible-iterator | 0.3.0 | MIT OR Apache-2.0 | https://github.com/sfackler/rust-fallible-iterator |
| fallible-streaming-iterator | 0.1.9 | MIT OR Apache-2.0 | https://github.com/sfackler/fallible-streaming-iterator |
| fastrand | 2.5.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/fastrand |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | https://github.com/image-rs/fdeflate |
| fiat-crypto | 0.3.0 | MIT OR Apache-2.0 OR BSD-1-Clause | https://github.com/mit-plv/fiat-crypto |
| field-offset | 0.3.6 | MIT OR Apache-2.0 | https://github.com/Diggsey/rust-field-offset |
| file-id | 0.2.3 | MIT OR Apache-2.0 | https://github.com/notify-rs/notify.git |
| filetime | 0.2.30 | MIT OR Apache-2.0 | https://github.com/alexcrichton/filetime |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | https://github.com/rust-lang/flate2-rs |
| fnv | 1.0.7 | Apache-2.0  OR  MIT | https://github.com/servo/rust-fnv |
| foldhash | 0.2.0 | Zlib | https://github.com/orlp/foldhash |
| foreign-types | 0.5.0 | MIT OR Apache-2.0 | https://github.com/sfackler/foreign-types |
| foreign-types-macros | 0.2.4 | MIT OR Apache-2.0 | https://github.com/sfackler/foreign-types |
| foreign-types-shared | 0.3.1 | MIT OR Apache-2.0 | https://github.com/sfackler/foreign-types |
| form_urlencoded | 1.2.3 | MIT OR Apache-2.0 | https://github.com/servo/rust-url |
| futures | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-channel | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-executor | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-io | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-lite | 2.7.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/futures-lite |
| futures-macro | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-sink | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-task | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| futures-util | 0.3.34 | MIT OR Apache-2.0 | https://github.com/rust-lang/futures-rs |
| gbm | 0.18.0 | MIT | https://github.com/Smithay/gbm.rs |
| gbm-sys | 0.4.0 | MIT | https://github.com/Drakulix/gbm.rs/tree/master/gbm-sys |
| gdk | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| gdk-pixbuf | 0.22.11 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| gdk-pixbuf-sys | 0.22.9 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| gdk-sys | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| gdkwayland-sys | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| gdkx11 | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| gdkx11-sys | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| gethostname | 1.1.0 | Apache-2.0 | https://codeberg.org/swsnr/gethostname.rs.git |
| getrandom | 0.2.17 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| getrandom | 0.4.4 | MIT OR Apache-2.0 | https://github.com/rust-random/getrandom |
| gio | 0.22.11 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| gio-sys | 0.22.11 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| gl | 0.14.0 | Apache-2.0 | https://github.com/brendanzab/gl-rs/ |
| glib | 0.22.11 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| glib-macros | 0.22.11 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| glib-sys | 0.22.11 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| glob | 0.3.4 | MIT OR Apache-2.0 | https://github.com/rust-lang/glob |
| gobject-sys | 0.22.9 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| gtk | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| gtk-sys | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| gtk3-macros | 0.19.0 | MIT | https://github.com/gtk-rs/gtk3-rs |
| hashbrown | 0.12.3 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hashbrown | 0.16.1 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/hashbrown |
| hashlink | 0.12.2 | MIT OR Apache-2.0 | https://github.com/djc/hashlink |
| heck | 0.5.0 | MIT OR Apache-2.0 | https://github.com/withoutboats/heck |
| hermit-abi | 0.5.3 | MIT OR Apache-2.0 | https://github.com/hermit-os/hermit-rs |
| hex | 0.4.3 | MIT OR Apache-2.0 | https://github.com/KokaKiwi/rust-hex |
| hmac | 0.13.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/MACs |
| html5ever | 0.40.1 | MIT OR Apache-2.0 | https://github.com/servo/html5ever |
| http | 1.6.0 | MIT OR Apache-2.0 | https://github.com/hyperium/http |
| http-body | 1.1.0 | MIT | https://github.com/hyperium/http-body |
| http-body-util | 0.1.5 | MIT | https://github.com/hyperium/http-body |
| httparse | 1.10.1 | MIT OR Apache-2.0 | https://github.com/seanmonstar/httparse |
| httpdate | 1.0.3 | MIT OR Apache-2.0 | https://github.com/pyfisch/httpdate |
| hybrid-array | 0.4.15 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hybrid-array |
| hyper | 1.13.1 | MIT | https://github.com/hyperium/hyper |
| hyper-rustls | 0.27.10 | Apache-2.0 OR ISC OR MIT | https://github.com/rustls/hyper-rustls |
| hyper-util | 0.1.21 | MIT | https://github.com/hyperium/hyper-util |
| iana-time-zone | 0.1.65 | MIT OR Apache-2.0 | https://github.com/strawlab/iana-time-zone |
| iana-time-zone-haiku | 0.1.2 | MIT OR Apache-2.0 | https://github.com/strawlab/iana-time-zone |
| ico | 0.6.0 | MIT | https://github.com/mdsteele/rust-ico |
| icu_collections | 2.1.1 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_locale_core | 2.1.1 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_normalizer | 2.1.1 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_normalizer_data | 2.1.1 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_properties | 2.1.2 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_properties_data | 2.1.2 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| icu_provider | 2.1.1 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| ident_case | 1.0.1 | MIT OR Apache-2.0 | https://github.com/TedDriggs/ident_case |
| idna | 1.1.0 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ |
| idna_adapter | 1.2.1 | Apache-2.0 OR MIT | https://github.com/hsivonen/idna_adapter |
| image | 0.25.9 | MIT OR Apache-2.0 | https://github.com/image-rs/image |
| indexmap | 1.9.3 | Apache-2.0 OR MIT | https://github.com/bluss/indexmap |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | https://github.com/indexmap-rs/indexmap |
| infer | 0.22.0 | MIT | https://github.com/bojand/infer |
| ipnet | 2.12.3 | MIT OR Apache-2.0 | https://github.com/krisprice/ipnet |
| itoa | 1.0.19 | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa |
| javascriptcore-rs | 2.1.0 | MIT | https://github.com/tauri-apps/javascriptcore-rs |
| javascriptcore-rs-sys | 2.1.0 | MIT | https://github.com/tauri-apps/javascriptcore-rs |
| jiff | 0.2.46 | Unlicense OR MIT | https://github.com/BurntSushi/jiff |
| jiff-core | 0.1.8 | Unlicense OR MIT | https://github.com/BurntSushi/jiff |
| jiff-static | 0.2.46 | Unlicense OR MIT | https://github.com/BurntSushi/jiff |
| jiff-tzdb | 0.1.10 | Unlicense OR MIT | https://github.com/BurntSushi/jiff |
| jiff-tzdb-platform | 0.1.3 | Unlicense OR MIT | https://github.com/BurntSushi/jiff |
| jni | 0.21.1 | MIT OR Apache-2.0 | https://github.com/jni-rs/jni-rs |
| jni | 0.22.5 | MIT OR Apache-2.0 | https://github.com/jni-rs/jni-rs |
| jni-macros | 0.22.5 | MIT OR Apache-2.0 | https://github.com/jni-rs/jni-rs |
| jni-sys | 0.3.1 | MIT OR Apache-2.0 | https://github.com/jni-rs/jni-sys |
| jni-sys | 0.4.1 | MIT OR Apache-2.0 | https://github.com/jni-rs/jni-sys |
| jni-sys-macros | 0.4.1 | MIT OR Apache-2.0 | https://github.com/jni-rs/jni-sys |
| js-sys | 0.3.107 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys |
| json-patch | 5.0.0 | MIT OR Apache-2.0 | https://github.com/idubrov/json-patch |
| jsonptr | 0.8.2 | MIT OR Apache-2.0 | https://github.com/chanced/jsonptr |
| keyboard-types | 0.8.3 | MIT OR Apache-2.0 | https://github.com/rust-windowing/keyboard-types |
| khronos-egl | 6.0.0 | MIT OR Apache-2.0 | https://github.com/timothee-haudebourg/khronos-egl |
| libappindicator | 0.10.0 | Apache-2.0 OR MIT | https://crates.io/crates/libappindicator/0.10.0 |
| libappindicator-sys | 0.10.0 | Apache-2.0 OR MIT | https://crates.io/crates/libappindicator-sys/0.10.0 |
| libc | 0.2.191 | MIT OR Apache-2.0 | https://github.com/rust-lang/libc |
| libdbus-sys | 0.2.7 | Apache-2.0 OR MIT | https://github.com/diwic/dbus-rs |
| libloading | 0.8.9 | ISC | https://github.com/nagisa/rust_libloading/ |
| libloading | 0.9.1 | ISC | https://github.com/nagisa/rust_libloading/ |
| libredox | 0.1.25 | MIT | https://gitlab.redox-os.org/redox-os/libredox.git |
| libspa | 0.10.1 | MIT | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| libspa-sys | 0.10.1 | MIT | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| libsqlite3-sys | 0.38.2 | MIT | https://github.com/rusqlite/rusqlite |
| libwayshot-xcap | 0.3.3 | BSD-2-Clause | https://github.com/nashaofu/wayshot |
| link-section | 0.19.4 | Apache-2.0 OR MIT | https://github.com/mmastrac/linktime |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| linux-raw-sys | 0.4.15 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| linux-raw-sys | 0.9.4 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/sunfishcode/linux-raw-sys |
| listeners | 0.6.1 | MIT | https://github.com/GyulyVGC/listeners |
| litemap | 0.8.3 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| log | 0.4.35 | MIT OR Apache-2.0 | https://github.com/rust-lang/log |
| markup5ever | 0.40.0 | MIT OR Apache-2.0 | https://github.com/servo/html5ever |
| memchr | 2.8.4 | Unlicense OR MIT | https://github.com/BurntSushi/memchr |
| memmap2 | 0.9.12 | MIT OR Apache-2.0 | https://github.com/RazrFalcon/memmap2-rs |
| memoffset | 0.9.1 | MIT | https://github.com/Gilnaa/memoffset |
| mime | 0.3.18 | MIT OR Apache-2.0 | https://github.com/hyperium/mime |
| minisign-verify | 0.3.2 | MIT | https://github.com/jedisct1/rust-minisign-verify |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| mio | 1.2.5 | MIT | https://github.com/tokio-rs/mio |
| moxcms | 0.7.11 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/moxcms.git |
| muda | 0.22.2 | Apache-2.0 OR MIT | https://github.com/tauri-apps/muda |
| ndk | 0.9.0 | MIT OR Apache-2.0 | https://github.com/rust-mobile/ndk |
| ndk-context | 0.1.1 | MIT OR Apache-2.0 | https://github.com/rust-windowing/android-ndk-rs |
| ndk-sys | 0.6.0+11769913 | MIT OR Apache-2.0 | https://github.com/rust-mobile/ndk |
| new_debug_unreachable | 1.0.6 | MIT | https://github.com/mbrubeck/rust-debug-unreachable |
| nix | 0.30.1 | MIT | https://github.com/nix-rust/nix |
| nom | 8.0.0 | MIT | https://github.com/rust-bakery/nom |
| ntapi | 0.4.3 | Apache-2.0 OR MIT | https://github.com/MSxDOS/ntapi |
| num_enum | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | https://github.com/illicitonion/num_enum |
| num_enum_derive | 0.7.6 | BSD-3-Clause OR MIT OR Apache-2.0 | https://github.com/illicitonion/num_enum |
| num-conv | 0.1.0 | MIT OR Apache-2.0 | https://github.com/jhpratt/num-conv |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | https://github.com/rust-num/num-traits |
| objc2 | 0.6.5 | MIT | https://github.com/madsmtm/objc2 |
| objc2-app-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-cloud-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-audio | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-audio-types | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-data | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-image | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-location | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-media | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-text | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-core-video | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-encode | 4.1.0 | MIT | https://github.com/madsmtm/objc2 |
| objc2-exception-helper | 0.1.1 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-foundation | 0.3.2 | MIT | https://github.com/madsmtm/objc2 |
| objc2-io-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-io-surface | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-osa-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-quartz-core | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-screen-capture-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-ui-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-uniform-type-identifiers | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-user-notifications | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| objc2-web-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | https://github.com/madsmtm/objc2 |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | https://github.com/matklad/once_cell |
| openssl-probe | 0.2.2 | MIT OR Apache-2.0 | https://github.com/rustls/openssl-probe |
| option-ext | 0.2.0 | MPL-2.0 | https://github.com/soc/option-ext.git |
| ordered-stream | 0.2.0 | MIT OR Apache-2.0 | https://github.com/danieldg/ordered-stream |
| osakit | 0.3.1 | MIT OR Apache-2.0 | https://github.com/mdevils/rust-osakit |
| pango | 0.22.9 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| pango-sys | 0.22.11 | MIT | https://github.com/gtk-rs/gtk-rs-core |
| parking | 2.2.1 | Apache-2.0 OR MIT | https://github.com/smol-rs/parking |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | https://github.com/Amanieu/parking_lot |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | https://github.com/servo/rust-url/ |
| phf | 0.14.0 | MIT | https://github.com/rust-phf/rust-phf |
| phf_generator | 0.14.0 | MIT | https://github.com/rust-phf/rust-phf |
| phf_macros | 0.14.0 | MIT | https://github.com/rust-phf/rust-phf |
| phf_shared | 0.14.0 | MIT | https://github.com/rust-phf/rust-phf |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT | https://github.com/taiki-e/pin-project-lite |
| piper | 0.2.5 | MIT OR Apache-2.0 | https://github.com/smol-rs/piper |
| pipewire | 0.10.1 | MIT | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| pipewire-sys | 0.10.1 | MIT | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| plist | 1.8.0 | MIT | https://github.com/ebarnard/rust-plist/ |
| png | 0.18.1 | MIT OR Apache-2.0 | https://github.com/image-rs/image-png |
| polling | 3.12.0 | Apache-2.0 OR MIT | https://github.com/smol-rs/polling |
| pollster | 1.0.3 | MIT OR Apache-2.0 | https://github.com/zesterer/pollster |
| portable-atomic | 1.15.0 | Apache-2.0 OR MIT | https://github.com/taiki-e/portable-atomic |
| portable-atomic-util | 0.2.8 | Apache-2.0 OR MIT | https://github.com/taiki-e/portable-atomic-util |
| potential_utf | 0.1.6 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| powerfmt | 0.2.1 | MIT OR Apache-2.0 | https://github.com/jhpratt/powerfmt |
| precomputed-hash | 0.1.1 | MIT | https://github.com/emilio/precomputed-hash |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 | https://github.com/bkchr/proc-macro-crate |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 |
| process-wrap | 8.2.2 | Apache-2.0 OR MIT | https://github.com/watchexec/process-wrap |
| pxfm | 0.1.30 | BSD-3-Clause OR Apache-2.0 | https://github.com/awxkee/pxfm |
| quick-xml | 0.38.4 | MIT | https://github.com/tafia/quick-xml |
| quick-xml | 0.41.0 | MIT | https://github.com/tafia/quick-xml |
| quote | 1.0.47 | MIT OR Apache-2.0 | https://github.com/dtolnay/quote |
| r-efi | 5.3.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | https://github.com/r-efi/r-efi |
| r-efi | 7.2.0 | MIT OR Apache-2.0 OR LGPL-2.1-or-later | https://github.com/r-efi/r-efi |
| rand | 0.10.4 | MIT OR Apache-2.0 | https://github.com/rust-random/rand |
| rand_core | 0.10.1 | MIT OR Apache-2.0 | https://github.com/rust-random/rand_core |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | https://github.com/rust-windowing/raw-window-handle |
| redox_syscall | 0.5.18 | MIT | https://gitlab.redox-os.org/redox-os/syscall |
| redox_users | 0.5.3 | MIT | https://gitlab.redox-os.org/redox-os/users |
| ref-cast | 1.0.27 | MIT OR Apache-2.0 | https://github.com/dtolnay/ref-cast |
| ref-cast-impl | 1.0.27 | MIT OR Apache-2.0 | https://github.com/dtolnay/ref-cast |
| regex | 1.13.2 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| regex-automata | 0.4.19 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| regex-syntax | 0.8.12 | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| reqwest | 0.13.5 | MIT OR Apache-2.0 | https://github.com/seanmonstar/reqwest |
| rfd | 0.18.0 | MIT | https://github.com/PolyMeilex/rfd |
| ring | 0.17.14 | Apache-2.0 AND ISC | https://github.com/briansmith/ring |
| rsqlite-vfs | 0.1.1 | MIT | https://crates.io/crates/rsqlite-vfs/0.1.1 |
| rusqlite | 0.40.2 | MIT | https://github.com/rusqlite/rusqlite |
| rustc-hash | 2.1.4 | Apache-2.0 OR MIT | https://github.com/rust-lang/rustc-hash |
| rustix | 0.38.44 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/rustix |
| rustls | 0.23.46 | Apache-2.0 OR ISC OR MIT | https://github.com/rustls/rustls |
| rustls-native-certs | 0.8.5 | Apache-2.0 OR ISC OR MIT | https://github.com/rustls/rustls-native-certs |
| rustls-pki-types | 1.16.0 | MIT OR Apache-2.0 | https://github.com/rustls/pki-types |
| rustls-platform-verifier | 0.7.1 | MIT OR Apache-2.0 | https://github.com/rustls/rustls-platform-verifier |
| rustls-platform-verifier-android | 0.2.0 | MIT OR Apache-2.0 | https://github.com/rustls/rustls-platform-verifier |
| rustls-webpki | 0.103.17 | ISC | https://github.com/rustls/webpki |
| rustversion | 1.0.23 | MIT OR Apache-2.0 | https://github.com/dtolnay/rustversion |
| same-file | 1.0.6 | Unlicense OR MIT | https://github.com/BurntSushi/same-file |
| schannel | 0.1.31 | MIT | https://github.com/steffengy/schannel-rs |
| schemars | 0.8.22 | MIT | https://github.com/GREsau/schemars |
| schemars | 0.9.0 | MIT | https://github.com/GREsau/schemars |
| schemars | 1.2.3 | MIT | https://github.com/GREsau/schemars |
| schemars_derive | 0.8.22 | MIT | https://github.com/GREsau/schemars |
| scoped-tls | 1.0.1 | MIT OR Apache-2.0 | https://github.com/alexcrichton/scoped-tls |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | https://github.com/bluss/scopeguard |
| security-framework | 3.7.0 | MIT OR Apache-2.0 | https://github.com/kornelski/rust-security-framework |
| security-framework-sys | 2.17.0 | MIT OR Apache-2.0 | https://github.com/kornelski/rust-security-framework |
| selectors | 0.41.0 | MPL-2.0 | https://github.com/servo/stylo |
| semver | 1.0.28 | MIT OR Apache-2.0 | https://github.com/dtolnay/semver |
| serde | 1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_derive_internals | 0.29.1 | MIT OR Apache-2.0 | https://github.com/serde-rs/serde |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | https://github.com/serde-rs/json |
| serde_repr | 0.1.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/serde-repr |
| serde_spanned | 1.1.3 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| serde_with | 3.17.0 | MIT OR Apache-2.0 | https://github.com/jonasbb/serde_with/ |
| serde_with_macros | 3.17.0 | MIT OR Apache-2.0 | https://github.com/jonasbb/serde_with/ |
| serde-untagged | 0.1.9 | MIT OR Apache-2.0 | https://github.com/dtolnay/serde-untagged |
| serialize-to-javascript | 0.1.2 | MIT OR Apache-2.0 | https://github.com/chippers/serialize-to-javascript |
| serialize-to-javascript-impl | 0.1.2 | MIT OR Apache-2.0 | https://github.com/chippers/serialize-to-javascript |
| servo_arc | 0.5.0 | MIT OR Apache-2.0 | https://github.com/servo/stylo |
| sha1 | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| sha2 | 0.11.0 | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| signal-hook-registry | 1.4.9 | MIT OR Apache-2.0 | https://github.com/vorner/signal-hook |
| simd_cesu8 | 1.2.1 | Apache-2.0 OR MIT | https://github.com/seancroach/simd_cesu8 |
| simd-adler32 | 0.3.10 | MIT | https://github.com/mcountryman/simd-adler32 |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 | https://github.com/rusticstuff/simdutf8 |
| similar | 2.7.0 | Apache-2.0 | https://github.com/mitsuhiko/similar |
| siphasher | 1.0.4 | MIT OR Apache-2.0 | https://github.com/jedisct1/rust-siphash |
| slab | 0.4.12 | MIT | https://github.com/tokio-rs/slab |
| smallvec | 1.16.6 | MIT OR Apache-2.0 | https://github.com/smallvec/smallvec |
| socket2 | 0.6.5 | MIT OR Apache-2.0 | https://github.com/rust-lang/socket2 |
| softbuffer | 0.4.8 | MIT OR Apache-2.0 | https://github.com/rust-windowing/softbuffer |
| soup3 | 0.9.0 | MIT | https://gitlab.gnome.org/World/Rust/soup3-rs |
| soup3-sys | 0.9.0 | MIT | https://gitlab.gnome.org/World/Rust/soup3-rs |
| sqlite-wasm-rs | 0.5.5 | MIT | https://github.com/Spxg/sqlite-wasm-rs |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | https://github.com/storyyeller/stable_deref_trait |
| string_cache | 0.11.0 | MIT OR Apache-2.0 | https://github.com/servo/string-cache |
| strsim | 0.11.1 | MIT | https://github.com/rapidfuzz/strsim-rs |
| subtle | 2.6.1 | BSD-3-Clause | https://github.com/dalek-cryptography/subtle |
| swift-rs | 1.0.9 | MIT OR Apache-2.0 | https://github.com/Brendonovich/swift-rs |
| syn | 2.0.119 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| syn | 3.0.10 | MIT OR Apache-2.0 | https://github.com/dtolnay/syn |
| sync_wrapper | 1.0.3 | Apache-2.0 | https://github.com/Actyx/sync_wrapper |
| synstructure | 0.14.0 | MIT | https://github.com/mystor/synstructure |
| sysinfo | 0.40.5 | MIT | https://github.com/GuillaumeGomez/sysinfo |
| system-configuration | 0.7.0 | MIT OR Apache-2.0 | https://github.com/mullvad/system-configuration-rs |
| system-configuration-sys | 0.6.0 | MIT OR Apache-2.0 | https://github.com/mullvad/system-configuration-rs |
| tao | 0.38.0 | Apache-2.0 | https://github.com/tauri-apps/tao |
| tao-macros | 0.1.4 | MIT OR Apache-2.0 | https://github.com/tauri-apps/tao |
| tar | 0.4.47 | MIT OR Apache-2.0 | https://github.com/composefs/tar-rs |
| tauri | 2.13.0 | Apache-2.0 OR MIT | https://github.com/tauri-apps/tauri |
| tauri-codegen | 2.8.0 | Apache-2.0 OR MIT | https://github.com/tauri-apps/tauri |
| tauri-macros | 2.8.0 | Apache-2.0 OR MIT | https://github.com/tauri-apps/tauri |
| tauri-plugin-dialog | 2.9.0 | Apache-2.0 OR MIT | https://github.com/tauri-apps/plugins-workspace |
| tauri-plugin-fs | 2.8.0 | Apache-2.0 OR MIT | https://github.com/tauri-apps/plugins-workspace |
| tauri-plugin-single-instance | 2.4.5 | Apache-2.0 OR MIT | https://github.com/tauri-apps/plugins-workspace |
| tauri-plugin-updater | 2.14.1 | Apache-2.0 OR MIT | https://github.com/tauri-apps/plugins-workspace |
| tauri-runtime | 2.13.0 | Apache-2.0 OR MIT | https://github.com/tauri-apps/tauri |
| tauri-runtime-wry | 2.13.0 | Apache-2.0 OR MIT | https://github.com/tauri-apps/tauri |
| tauri-utils | 2.11.0 | Apache-2.0 OR MIT | https://github.com/tauri-apps/tauri |
| tauri-winrt-notification | 0.8.1 | MIT OR Apache-2.0 | https://github.com/tauri-apps/winrt-notification |
| tempfile | 3.27.0 | MIT OR Apache-2.0 | https://github.com/Stebalien/tempfile |
| tendril | 0.5.1 | MIT OR Apache-2.0 | https://github.com/servo/html5ever |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | https://github.com/dtolnay/thiserror |
| time | 0.3.45 | MIT OR Apache-2.0 | https://github.com/time-rs/time |
| time-core | 0.1.7 | MIT OR Apache-2.0 | https://github.com/time-rs/time |
| time-macros | 0.2.25 | MIT OR Apache-2.0 | https://github.com/time-rs/time |
| tinystr | 0.8.5 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| tokio | 1.54.1 | MIT | https://github.com/tokio-rs/tokio |
| tokio-macros | 2.7.2 | MIT | https://github.com/tokio-rs/tokio |
| tokio-rustls | 0.26.6 | MIT OR Apache-2.0 | https://github.com/rustls/tokio-rustls |
| tokio-tungstenite | 0.30.0 | MIT | https://github.com/snapview/tokio-tungstenite |
| tokio-util | 0.7.20 | MIT | https://github.com/tokio-rs/tokio |
| toml | 1.2.3+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_datetime | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_edit | 0.25.21+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_parser | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| toml_writer | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | https://github.com/toml-rs/toml |
| tower | 0.5.3 | MIT | https://github.com/tower-rs/tower |
| tower-http | 0.6.11 | MIT | https://github.com/tower-rs/tower-http |
| tower-layer | 0.3.3 | MIT | https://github.com/tower-rs/tower |
| tower-service | 0.3.3 | MIT | https://github.com/tower-rs/tower |
| tracing | 0.1.44 | MIT | https://github.com/tokio-rs/tracing |
| tracing-attributes | 0.1.31 | MIT | https://github.com/tokio-rs/tracing |
| tracing-core | 0.1.36 | MIT | https://github.com/tokio-rs/tracing |
| tray-icon | 0.27.0 | MIT OR Apache-2.0 | https://github.com/tauri-apps/tray-icon |
| try-lock | 0.2.5 | MIT | https://github.com/seanmonstar/try-lock |
| tungstenite | 0.30.0 | MIT OR Apache-2.0 | https://github.com/snapview/tungstenite-rs |
| typed-path | 0.13.0 | MIT OR Apache-2.0 | https://github.com/chipsenkbeil/typed-path |
| typeid | 1.0.3 | MIT OR Apache-2.0 | https://github.com/dtolnay/typeid |
| typenum | 1.20.1 | MIT OR Apache-2.0 | https://github.com/paholg/typenum |
| uds_windows | 1.2.1 | MIT | https://github.com/haraldh/rust_uds_windows |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident |
| unicode-properties | 0.1.5 | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/unicode-rs/unicode-properties |
| unicode-segmentation | 1.13.3 | MIT OR Apache-2.0 | https://github.com/unicode-rs/unicode-segmentation |
| untrusted | 0.9.0 | ISC | https://github.com/briansmith/untrusted |
| url | 2.5.9 | MIT OR Apache-2.0 | https://github.com/servo/rust-url |
| urlpattern | 0.6.0 | MIT | https://github.com/denoland/rust-urlpattern |
| utf_types | 1.0.0 | Apache-2.0 OR MIT | https://github.com/hsivonen/utf_types |
| utf8_iter | 1.1.0 | Apache-2.0 OR MIT | https://github.com/hsivonen/utf8_iter |
| uuid | 1.26.1 | Apache-2.0 OR MIT | https://github.com/uuid-rs/uuid |
| walkdir | 2.5.1 | Unlicense OR MIT | https://github.com/BurntSushi/walkdir |
| want | 0.3.2 | MIT | https://github.com/seanmonstar/want |
| wasi | 0.11.1+wasi-snapshot-preview1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/wasi |
| wasip2 | 1.0.1+wasi-0.2.4 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/wasi-rs |
| wasm-bindgen | 0.2.130 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen |
| wasm-bindgen-futures | 0.4.80 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures |
| wasm-bindgen-macro | 0.2.130 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro |
| wasm-bindgen-macro-support | 0.2.130 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support |
| wasm-bindgen-shared | 0.2.130 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared |
| wasm-streams | 0.5.0 | MIT OR Apache-2.0 | https://github.com/MattiasBuelens/wasm-streams/ |
| wayland-backend | 0.3.17 | MIT | https://github.com/smithay/wayland-rs |
| wayland-client | 0.31.15 | MIT | https://github.com/smithay/wayland-rs |
| wayland-protocols | 0.32.12 | MIT | https://github.com/smithay/wayland-rs |
| wayland-protocols-wlr | 0.3.12 | MIT | https://github.com/smithay/wayland-rs |
| wayland-scanner | 0.31.11 | MIT | https://github.com/smithay/wayland-rs |
| wayland-server | 0.31.14 | MIT | https://github.com/smithay/wayland-rs |
| wayland-sys | 0.31.11 | MIT | https://github.com/smithay/wayland-rs |
| web_atoms | 0.3.0 | MIT OR Apache-2.0 | https://github.com/servo/html5ever |
| web-sys | 0.3.107 | MIT OR Apache-2.0 | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys |
| web-time | 1.1.0 | MIT OR Apache-2.0 | https://github.com/daxpedda/web-time |
| webkit2gtk | 3.1.0 | MIT | https://github.com/tauri-apps/webkit2gtk-rs |
| webkit2gtk-sys | 3.1.0 | MIT | https://github.com/tauri-apps/webkit2gtk-rs |
| webpki-root-certs | 1.0.12 | CDLA-Permissive-2.0 | https://github.com/rustls/webpki-roots |
| webpki-roots | 1.0.12 | CDLA-Permissive-2.0 | https://github.com/rustls/webpki-roots |
| webview2-com | 0.39.1 | MIT | https://github.com/wravery/webview2-rs |
| webview2-com-macros | 0.8.1 | MIT | https://github.com/wravery/webview2-rs |
| webview2-com-sys | 0.39.1 | MIT | https://github.com/wravery/webview2-rs |
| whichdisk | 0.7.0 | MIT OR Apache-2.0 | https://github.com/al8n/whichdisk |
| widestring | 1.2.1 | MIT OR Apache-2.0 | https://github.com/VoidStarKat/widestring-rs |
| winapi | 0.3.9 | MIT OR Apache-2.0 | https://github.com/retep998/winapi-rs |
| winapi-i686-pc-windows-gnu | 0.4.0 | MIT OR Apache-2.0 | https://github.com/retep998/winapi-rs |
| winapi-util | 0.1.11 | Unlicense OR MIT | https://github.com/BurntSushi/winapi-util |
| winapi-x86_64-pc-windows-gnu | 0.4.0 | MIT OR Apache-2.0 | https://github.com/retep998/winapi-rs |
| window-vibrancy | 0.8.1 | Apache-2.0 OR MIT | https://github.com/tauri-apps/tauri-plugin-vibrancy |
| windows | 0.61.3 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows | 0.62.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_aarch64_gnullvm | 0.42.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_aarch64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_aarch64_gnullvm | 0.53.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_aarch64_msvc | 0.42.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_aarch64_msvc | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_aarch64_msvc | 0.53.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_i686_gnu | 0.42.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_i686_gnu | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_i686_gnu | 0.53.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_i686_gnullvm | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_i686_gnullvm | 0.53.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_i686_msvc | 0.42.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_i686_msvc | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_i686_msvc | 0.53.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_gnu | 0.42.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_gnu | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_gnu | 0.53.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_gnullvm | 0.42.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_gnullvm | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_gnullvm | 0.53.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_msvc | 0.42.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows_x86_64_msvc | 0.53.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-collections | 0.2.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-collections | 0.3.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-core | 0.61.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-future | 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-future | 0.3.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-link | 0.1.3 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-link | 0.100.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-link | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-numerics | 0.2.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-numerics | 0.3.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-registry | 0.6.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-result | 0.3.4 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-strings | 0.4.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys | 0.101.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys | 0.45.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys | 0.52.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys | 0.60.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-targets | 0.42.2 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-targets | 0.53.5 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-threading | 0.1.0 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-threading | 0.2.1 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| windows-version | 0.1.7 | MIT OR Apache-2.0 | https://github.com/microsoft/windows-rs |
| winnow | 0.7.15 | MIT | https://github.com/winnow-rs/winnow |
| winnow | 1.0.5 | MIT | https://github.com/winnow-rs/winnow |
| wit-bindgen | 0.46.0 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | https://github.com/bytecodealliance/wit-bindgen |
| writeable | 0.6.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| wry | 0.58.2 | Apache-2.0 OR MIT | https://github.com/tauri-apps/wry |
| x11 | 2.21.0 | MIT | https://github.com/AltF02/x11-rs.git |
| x11-dl | 2.21.0 | MIT | https://github.com/AltF02/x11-rs.git |
| x11rb | 0.13.2 | MIT OR Apache-2.0 | https://github.com/psychon/x11rb |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 | https://github.com/psychon/x11rb |
| xattr | 1.7.0 | MIT OR Apache-2.0 | https://github.com/Stebalien/xattr |
| xcap | 0.10.1 | Apache-2.0 | https://github.com/nashaofu/xcap.git |
| xcb | 1.7.1 | MIT | https://github.com/rust-x-bindings/rust-xcb |
| yoke | 0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| yoke-derive | 0.8.4 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zbus | 5.13.2 | MIT | https://github.com/z-galaxy/zbus/ |
| zbus | 6.6.0 | MIT | https://github.com/z-galaxy/zbus/ |
| zbus_macros | 5.13.2 | MIT | https://github.com/z-galaxy/zbus/ |
| zbus_macros | 6.6.0 | MIT | https://github.com/z-galaxy/zbus/ |
| zbus_names | 4.3.1 | MIT | https://github.com/z-galaxy/zbus/ |
| zbus_utils | 6.2.0 | MIT | https://github.com/z-galaxy/zbus/ |
| zcheapstr | 1.4.0 | MIT | https://github.com/z-galaxy/zcheapstr/ |
| zerofrom | 0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerofrom-derive | 0.1.8 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils |
| zeroize_derive | 1.5.0 | Apache-2.0 OR MIT | https://github.com/RustCrypto/utils |
| zerotrie | 0.2.5 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerovec | 0.11.9 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zerovec-derive | 0.11.7 | Unicode-3.0 | https://github.com/unicode-org/icu4x |
| zip | 2.6.1 | MIT | https://github.com/zip-rs/zip2.git |
| zip | 9.9.0 | MIT | https://github.com/zip-rs/zip2 |
| zlib-rs | 0.6.9 | Zlib | https://github.com/trifectatechfoundation/zlib-rs |
| zmij | 1.0.23 | MIT | https://github.com/dtolnay/zmij |
| zocket | 0.2.1 | MIT | https://github.com/z-galaxy/zocket |
| zopfli | 0.8.4 | Apache-2.0 | https://github.com/zopfli-rs/zopfli |
| zruntime | 0.2.5 | MIT | https://github.com/z-galaxy/zruntime |
| zvariant | 5.9.2 | MIT | https://github.com/z-galaxy/zbus/ |
| zvariant_derive | 5.9.2 | MIT | https://github.com/z-galaxy/zbus/ |
| zvariant_utils | 3.3.0 | MIT | https://github.com/z-galaxy/zbus/ |

## JavaScript packages that ship in apps/extension (22)

The browser extension. Includes the Svelte runtime, which the build compiles into the extension.

| Name | Version | Licence | Source |
| --- | --- | --- | --- |
| @jridgewell/gen-mapping | 0.3.13 | MIT | https://github.com/jridgewell/sourcemaps |
| @jridgewell/remapping | 2.3.5 | MIT | https://github.com/jridgewell/sourcemaps |
| @jridgewell/resolve-uri | 3.1.3 | MIT | https://github.com/jridgewell/resolve-uri |
| @jridgewell/sourcemap-codec | 1.6.0 | MIT | https://github.com/jridgewell/sourcemaps |
| @jridgewell/trace-mapping | 0.3.31 | MIT | https://github.com/jridgewell/sourcemaps |
| @noble/curves | 2.5.0 | MIT | https://github.com/paulmillr/noble-curves |
| @noble/hashes | 2.5.0 | MIT | https://github.com/paulmillr/noble-hashes |
| @sveltejs/acorn-typescript | 1.0.13 | MIT | https://github.com/sveltejs/acorn-typescript |
| @types/estree | 1.0.11 | MIT | https://github.com/DefinitelyTyped/DefinitelyTyped |
| @typescript-eslint/types | 8.75.0 | MIT | https://github.com/typescript-eslint/typescript-eslint |
| acorn | 8.19.0 | MIT | https://github.com/acornjs/acorn |
| aria-query | 5.3.1 | Apache-2.0 | https://github.com/A11yance/aria-query |
| axobject-query | 4.1.0 | Apache-2.0 | https://github.com/A11yance/axobject-query |
| clsx | 2.1.1 | MIT | https://github.com/lukeed/clsx |
| devalue | 6.0.4 | MIT | https://github.com/sveltejs/devalue |
| esm-env | 1.2.2 | MIT | https://github.com/benmccann/esm-env |
| esrap | 2.4.2 | MIT | https://github.com/sveltejs/esrap |
| is-reference | 3.0.3 | MIT | https://github.com/Rich-Harris/is-reference |
| locate-character | 3.0.0 | MIT | https://gitlab.com/Rich-Harris/locate-character |
| magic-string | 0.30.21 | MIT | https://github.com/Rich-Harris/magic-string |
| svelte | 5.60.2 | MIT | https://github.com/sveltejs/svelte |
| zimmerframe | 1.1.5 | MIT | https://github.com/sveltejs/zimmerframe |

## JavaScript packages that ship in apps/desktop (21)

The desktop app's window. Includes the Svelte runtime, which the build compiles into the window.

| Name | Version | Licence | Source |
| --- | --- | --- | --- |
| @jridgewell/gen-mapping | 0.3.13 | MIT | https://github.com/jridgewell/sourcemaps |
| @jridgewell/remapping | 2.3.5 | MIT | https://github.com/jridgewell/sourcemaps |
| @jridgewell/resolve-uri | 3.1.3 | MIT | https://github.com/jridgewell/resolve-uri |
| @jridgewell/sourcemap-codec | 1.6.0 | MIT | https://github.com/jridgewell/sourcemaps |
| @jridgewell/trace-mapping | 0.3.31 | MIT | https://github.com/jridgewell/sourcemaps |
| @sveltejs/acorn-typescript | 1.0.13 | MIT | https://github.com/sveltejs/acorn-typescript |
| @tauri-apps/api | 2.13.0 | Apache-2.0 OR MIT | https://github.com/tauri-apps/tauri |
| @types/estree | 1.0.11 | MIT | https://github.com/DefinitelyTyped/DefinitelyTyped |
| @typescript-eslint/types | 8.75.0 | MIT | https://github.com/typescript-eslint/typescript-eslint |
| acorn | 8.19.0 | MIT | https://github.com/acornjs/acorn |
| aria-query | 5.3.1 | Apache-2.0 | https://github.com/A11yance/aria-query |
| axobject-query | 4.1.0 | Apache-2.0 | https://github.com/A11yance/axobject-query |
| clsx | 2.1.1 | MIT | https://github.com/lukeed/clsx |
| devalue | 6.0.4 | MIT | https://github.com/sveltejs/devalue |
| esm-env | 1.2.2 | MIT | https://github.com/benmccann/esm-env |
| esrap | 2.4.2 | MIT | https://github.com/sveltejs/esrap |
| is-reference | 3.0.3 | MIT | https://github.com/Rich-Harris/is-reference |
| locate-character | 3.0.0 | MIT | https://gitlab.com/Rich-Harris/locate-character |
| magic-string | 0.30.21 | MIT | https://github.com/Rich-Harris/magic-string |
| svelte | 5.60.2 | MIT | https://github.com/sveltejs/svelte |
| zimmerframe | 1.1.5 | MIT | https://github.com/sveltejs/zimmerframe |

## Bundled fonts (3)

Shipped with the desktop app. Each folder under `design/fonts` keeps the upstream licence text unchanged, and the app ships a copy beside the fonts.

| Name | Version | Licence | Source |
| --- | --- | --- | --- |
| atkinson-hyperlegible-mono | bundled in the desktop app | OFL-1.1 | https://github.com/googlefonts/atkinson-hyperlegible-next-mono |
| atkinson-hyperlegible-next | bundled in the desktop app | OFL-1.1 | https://github.com/googlefonts/atkinson-hyperlegible-next |
| fraunces | bundled in the desktop app | OFL-1.1 | https://github.com/undercasetype/Fraunces |

## Used only to build or test (not shipped)

### Rust build-time crates (39)

- MIT OR Apache-2.0 (18): annotate-snippets 0.11.5, anstyle 1.0.15, cc 1.13.0, cfg-expr 0.20.11, either 1.19.0, find-msvc-tools 0.1.17, itertools 0.13.0, minimal-lexical 0.2.1, pkg-config 0.3.34, rustc_version 0.4.1, shlex 1.3.0, shlex 2.0.1, string_cache_codegen 0.11.2, system-deps 7.0.8, system-deps 9.0.1, unicode-width 0.2.3, vcpkg 0.2.15, version_check 0.9.5
- MIT (10): cfg_aliases 0.2.2, embed-resource 3.0.12, nom 7.1.3, phf_codegen 0.14.0, tauri-winres 0.3.7, version-compare 0.2.1, vswhom 0.1.0, vswhom-sys 0.1.3, winreg 0.56.0, xml-rs 0.8.29
- Apache-2.0 OR MIT (5): autocfg 1.5.1, cargo_toml 1.0.1, cexpr 0.6.0, tauri-build 2.8.0, tauri-plugin 2.8.0
- Apache-2.0 (3): clang-sys 1.9.1, gl_generator 0.14.0, khronos_api 3.1.0
- Apache-2.0 WITH LLVM-exception (1): target-lexicon 0.13.5
- BSD-3-Clause (1): bindgen 0.72.1
- MIT OR Apache-2.0 OR Zlib (1): static_vcruntime 3.0.0

### Rust crates used only by tests (14)

- MIT OR Apache-2.0 (10): ppv-lite86 0.2.21, proptest 1.11.0, quick-error 1.2.3, rand 0.9.5, rand_chacha 0.9.0, rand_core 0.9.5, rand_xorshift 0.4.0, rusty-fork 0.3.1, unarray 0.1.4, wait-timeout 0.2.1
- Apache-2.0 OR MIT (2): bit-set 0.8.0, bit-vec 0.8.0
- BSD-2-Clause OR Apache-2.0 OR MIT (2): zerocopy 0.8.66, zerocopy-derive 0.8.66

### JavaScript development tools (329)

- MIT (237): @cacheable/memory 2.2.0, @cacheable/utils 2.5.0, @eslint-community/eslint-utils 4.10.1, @eslint-community/regexpp 4.12.4, @eslint/js 10.0.1, @exodus/bytes 1.16.0, @keyv/bigmap 1.3.1, @keyv/serialize 1.1.1, @oxc-project/types 0.160.0, @rolldown/pluginutils 1.1.1, @sveltejs/load-config 0.2.3, @sveltejs/vite-plugin-svelte 7.3.3, @types/chai 5.2.3, @types/chrome 0.3.10, @types/deep-eql 4.0.2, @types/esrecurse 4.3.1, @types/har-format 1.2.16, @types/json-schema 7.0.15, @types/node 22.20.7, @types/node 26.6.11, @types/sinonjs__fake-timers 15.0.1, @types/split2 4.2.3, @types/ws 8.18.2, @typescript-eslint/eslint-plugin 8.75.0, @typescript-eslint/parser 8.75.0, @typescript-eslint/project-service 8.75.0, @typescript-eslint/scope-manager 8.75.0, @typescript-eslint/tsconfig-utils 8.75.0, @typescript-eslint/type-utils 8.75.0, @typescript-eslint/typescript-estree 8.75.0, @typescript-eslint/utils 8.75.0, @typescript-eslint/visitor-keys 8.75.0, @vitest/mocker 5.1.2, @vitest/spy 5.1.2, @wdio/config 10.2.0, @wdio/logger 10.2.0, @wdio/protocols 10.2.0, @wdio/repl 10.2.0, @wdio/types 10.2.0, @wdio/utils 10.2.0, abort-controller 3.0.0, acorn-jsx 5.3.2, agent-base 9.0.0, ajv 6.15.0, ansi-regex 6.6.0, ansi-styles 4.3.0, ansi-styles 6.2.3, archiver 8.0.0, assertion-error 2.0.1, async 3.2.6, balanced-match 4.0.4, base64-js 1.5.1, bcp-47 2.1.2, bcp-47-match 2.0.3, brace-expansion 5.1.4, buffer 6.0.3, buffer-crc32 1.0.0, cacheable 2.5.0, chai 6.3.0, chalk 4.1.2, chalk 6.0.1, cheerio 1.2.0, chokidar 4.0.3, color-convert 2.0.1, color-name 1.1.4, commander 9.5.0, compress-commons 7.0.1, core-util-is 1.0.3, crc32-stream 7.0.1, cross-spawn 7.1.2, css-shorthand-properties 1.1.2, data-urls 8.0.0, debug 4.4.3, decamelize 6.0.1, decamelize 7.0.0, decimal.js 10.6.0, deep-is 0.1.4, dom-serializer 2.0.0, edgedriver 8.0.0, emoji-regex 10.6.0, encoding-sniffer 0.2.1, es-module-lexer 2.3.2, escalade 3.2.0, escape-string-regexp 4.0.0, eslint 10.16.0, eslint-plugin-svelte 3.24.1, estree-walker 3.0.3, event-target-shim 5.0.1, events 3.3.0, fast-deep-equal 3.1.3, fast-fifo 1.3.2, fast-json-stable-stringify 2.1.0, fast-levenshtein 2.0.6, fdir 6.5.0, file-entry-cache 11.1.5, find-up 5.0.0, flat-cache 6.1.23, geckodriver 8.0.0, get-east-asian-width 1.7.0, get-port 7.2.0, globals 16.5.0, globals 17.15.0, grapheme-splitter 1.0.4, has-flag 4.0.0, hashery 1.5.1, hookified 1.15.1, hookified 2.2.0, html-encoding-sniffer 7.0.0, htmlfy 0.8.1, htmlparser2 10.1.0, https-proxy-agent 9.1.0, iconv-lite 0.6.3, ignore 5.3.2, ignore 7.0.17, immediate 3.0.6, import-meta-resolve 4.2.0, imurmurhash 0.1.4, is-alphabetical 2.0.1, is-alphanumerical 2.0.1, is-decimal 2.0.1, is-extglob 2.1.1, is-glob 4.0.3, is-plain-obj 4.1.0, is-potential-custom-element-name 1.0.1, is-stream 4.0.1, isarray 1.0.0, jiti 2.7.0, jsdom 31.0.1, json-schema-traverse 0.4.1, json-stable-stringify-without-jsonify 1.0.1, keyv 5.6.0, known-css-properties 0.37.0, lazystream 1.0.1, levn 0.4.1, lie 3.3.0, lilconfig 2.1.0, locate-path 6.0.0, lodash.clonedeep 4.5.0, loglevel 1.9.2, loglevel-plugin-prefix 0.8.4, magic-string 1.4.5, mitt 3.0.1, modern-tar 0.8.7, mri 1.2.0, ms 2.1.3, nanoid 3.3.20, natural-compare 1.4.0, non-error 0.1.0, normalize-path 3.0.0, obug 3.0.0, optionator 0.9.4, p-limit 3.1.0, p-locate 5.0.0, parse5 7.3.0, parse5 8.1.1, parse5-htmlparser2-tree-adapter 7.1.0, parse5-parser-stream 7.1.2, parse5-parser-stream 8.1.1, path-exists 4.0.0, path-key 3.1.1, picomatch 4.0.7, postcss 8.5.34, postcss-load-config 3.1.4, postcss-safe-parser 7.1.0, postcss-scss 4.0.9, postcss-selector-parser 7.2.1, prelude-ls 1.2.1, process 0.11.10, process-nextick-args 2.0.1, proxy-agent-negotiate 1.1.0, punycode 2.3.1, qified 0.10.1, query-selector-shadow-dom 1.0.1, readable-stream 2.3.8, readable-stream 4.8.0, readdirp 4.1.2, ret 0.5.1, rgb2hex 0.2.5, rolldown 1.3.4, sade 1.8.1, safaridriver 3.0.0, safe-buffer 5.1.2, safe-buffer 5.2.1, safe-regex2 5.1.2, safer-buffer 2.1.2, serialize-error 13.1.0, setimmediate 1.0.5, shebang-command 2.0.0, shebang-regex 3.0.0, std-env 4.3.0, streamx 2.28.1, string_decoder 1.1.1, string_decoder 1.4.0, string-width 7.2.0, string-width 8.3.0, strip-ansi 7.2.0, supports-color 7.2.0, svelte-check 4.7.9, svelte-eslint-parser 1.13.0, tagged-tag 1.0.0, tar-stream 3.3.0, teex 1.0.1, tinybench 6.2.5, tinyexec 1.5.1, tinyglobby 0.2.17, tldts 7.6.6, tldts-core 7.6.6, tr46 7.0.0, ts-api-utils 2.5.0, type-check 0.4.0, typescript-eslint 8.75.0, undici 7.30.5, undici 8.14.1, undici-types 6.21.0, undici-types 8.9.0, urlpattern-polyfill 10.1.0, userhome 1.0.1, util-deprecate 1.0.2, vite 8.4.1, vitefu 1.1.4, vitest 5.1.2, w3c-xmlserializer 6.0.0, wait-port 1.1.0, webdriver 10.2.0, webdriverio 10.2.0, whatwg-encoding 3.1.1, whatwg-mimetype 4.0.0, whatwg-mimetype 5.0.0, whatwg-url 17.3.0, why-is-node-running 3.2.1, word-wrap 1.2.5, wrap-ansi 9.0.2, ws 8.23.1, xmlchars 2.2.0, yargs 18.2.0, yocto-queue 0.1.0, zip-stream 7.0.5
- Apache-2.0 (35): @eslint/config-array 0.23.7, @eslint/config-helpers 0.7.0, @eslint/core 1.2.1, @eslint/object-schema 3.0.5, @eslint/plugin-kit 0.7.3, @humanfs/core 0.19.2, @humanfs/node 0.16.8, @humanfs/types 0.15.0, @humanwhocodes/module-importer 1.0.1, @humanwhocodes/retry 0.4.3, @playwright/test 1.65.2, @puppeteer/browsers 3.3.1, aria-query 5.3.2, b4a 1.9.1, bare-buffer 3.7.4, bare-events 2.10.3, bare-fs 4.8.8, bare-path 3.1.3, bare-stream 2.13.4, bare-url 2.7.0, crc-32 1.2.2, detect-libc 2.1.2, eslint-visitor-keys 3.4.3, eslint-visitor-keys 4.2.1, eslint-visitor-keys 5.0.1, events-universal 1.0.1, expect-type 1.4.0, locate-app 2.5.0, playwright 1.65.2, playwright-core 1.65.2, readdir-glob 3.0.0, spacetrim 0.11.59, text-decoder 1.2.7, typescript 6.0.3, xml-name-validator 5.0.0
- BSD-2-Clause (20): cheerio-select 2.1.0, css-select 5.2.2, css-what 6.2.2, domelementtype 2.3.0, domhandler 5.0.3, domutils 3.2.2, entities 4.5.0, entities 6.0.1, entities 7.0.1, entities 9.0.0, eslint-scope 8.4.0, eslint-scope 9.1.2, espree 10.4.0, espree 11.2.0, esrecurse 4.3.0, estraverse 5.3.0, esutils 2.0.3, nth-check 2.1.1, uri-js 4.4.1, webidl-conversions 8.0.1
- ISC (16): boolbase 1.0.0, cliui 9.0.1, electron-to-chromium 1.5.502, flatted 3.6.1, get-caller-file 2.0.5, glob-parent 6.0.2, inherits 2.0.4, isexe 2.0.0, picocolors 1.1.1, saxes 6.0.0, semver 7.8.6, split2 4.2.0, which 2.0.2, y18n 5.0.8, yaml 1.10.3, yargs-parser 22.0.0
- BlueOak-1.0.0 (7): @isaacs/nonrecursive-glob-match 1.1.0, glob 14.0.8, lru-cache 11.5.4, minimatch 10.2.6, minimatch 11.0.11, minipass 7.1.3, path-scurry 3.0.3
- BSD-3-Clause (6): @zip.js/zip.js 2.25.1, deepmerge-ts 8.0.2, esquery 1.7.0, ieee754 1.2.1, source-map-js 1.3.0, tough-cookie 6.1.0
- (MIT OR CC0-1.0) (2): type-fest 4.26.0, type-fest 5.10.0
-  (1): css-value 0.0.1
- (MIT AND Zlib) (1): pako 1.0.11
- (MIT OR GPL-3.0-or-later) (1): jszip 3.10.2
- Apache-2.0 OR MIT (1): @tauri-apps/cli 2.13.0
- CC-BY-4.0 (1): @promptbook/utils 0.69.5
- MPL-2.0 (1): lightningcss 1.33.0

Platform builds of those tools (40, one per system; their licence is that of the tool they belong to and is not read here): @rolldown/binding-android-arm-eabi 1.3.4, @rolldown/binding-android-arm64 1.3.4, @rolldown/binding-darwin-arm64 1.3.4, @rolldown/binding-darwin-x64 1.3.4, @rolldown/binding-freebsd-x64 1.3.4, @rolldown/binding-linux-arm-gnueabihf 1.3.4, @rolldown/binding-linux-arm64-gnu 1.3.4, @rolldown/binding-linux-arm64-musl 1.3.4, @rolldown/binding-linux-ppc64-gnu 1.3.4, @rolldown/binding-linux-s390x-gnu 1.3.4, @rolldown/binding-linux-x64-gnu 1.3.4, @rolldown/binding-linux-x64-musl 1.3.4, @rolldown/binding-openharmony-arm64 1.3.4, @rolldown/binding-wasm32-wasi 1.3.4, @rolldown/binding-win32-arm64-msvc 1.3.4, @rolldown/binding-win32-x64-msvc 1.3.4, @tauri-apps/cli-darwin-arm64 2.13.0, @tauri-apps/cli-darwin-x64 2.13.0, @tauri-apps/cli-linux-arm-gnueabihf 2.13.0, @tauri-apps/cli-linux-arm64-gnu 2.13.0, @tauri-apps/cli-linux-arm64-musl 2.13.0, @tauri-apps/cli-linux-riscv64-gnu 2.13.0, @tauri-apps/cli-linux-x64-gnu 2.13.0, @tauri-apps/cli-linux-x64-musl 2.13.0, @tauri-apps/cli-win32-arm64-msvc 2.13.0, @tauri-apps/cli-win32-ia32-msvc 2.13.0, @tauri-apps/cli-win32-x64-msvc 2.13.0, fsevents 2.3.3, lightningcss-android-arm64 1.33.0, lightningcss-darwin-arm64 1.33.0, lightningcss-darwin-x64 1.33.0, lightningcss-freebsd-x64 1.33.0, lightningcss-linux-arm-gnueabihf 1.33.0, lightningcss-linux-arm64-gnu 1.33.0, lightningcss-linux-arm64-musl 1.33.0, lightningcss-linux-x64-gnu 1.33.0, lightningcss-linux-x64-musl 1.33.0, lightningcss-win32-arm64-msvc 1.33.0, lightningcss-win32-x64-msvc 1.33.0, napi-windows-process-start-time 0.1.0.
