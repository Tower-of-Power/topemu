<!-- SPDX-License-Identifier: MPL-2.0 -->
# ADR-0023 — Interface translation with Project Fluent (`UX-B0`)

- Status: **accepted**
- Date: 2026-12-20
- Decider: orchestrator, under the owner's standing delegation (plan r3 approved)
- Scope: [#1038](https://github.com/Tower-of-Power/topemu/issues/1038) in epic [#1031](https://github.com/Tower-of-Power/topemu/issues/1031) (M-UX, plan r3 §4.1, §4.3, §7 B0)
- Related ADRs: [ADR-0014](0014-frontend-toolkit.md) (egui 0.37, `AccessKit`), [ADR-0006](0006-frontend-core-contract-and-video-backends.md) (option schemas); crate layering as enforced by [arch_lint.py](../../tools/arch_lint.py)
- External sources (crates.io, Apache-2.0 OR MIT): `fluent-bundle` 0.16.0, `fluent-syntax` 0.12.0, `unic-langid` 0.9.6, `sys-locale` 0.3.2

---

## 0. Decision in brief

1. **Project Fluent** is the translation format. The UI formats messages
   with `fluent-bundle`, the catalogue checks parse with `fluent-syntax`,
   locale tags are `unic-langid` identifiers, and `sys-locale` reads the
   system language for the `Auto` setting.
2. **A new host-only crate, `crates/top-i18n`**, owns the catalogues, the
   language negotiation, the `t!` macro and the `en-XA` pseudo-locale. Only
   `top-ui` and `top-app` may depend on it. `top-core` and `top-runtime`
   must never reach it, directly or transitively (`FORBIDDEN_TRANSITIVE`).
3. **`en-US` is the source of truth.** Every other catalogue translates it;
   a message missing from a translation falls back to it.
4. **Catalogues live in `locales/<tag>/<surface>.ftl`**, one file per
   surface, and every message carries a `# Context:` comment.
5. **Bidi isolation is off** (`set_use_isolating(false)`).
6. **Core option schemas stay English.** The UI translates them where it
   draws them, keyed by option key.
7. **`en-XA` is a deterministic pseudo-locale** used to find untranslated
   and truncated text.
8. **`locales/<lang>/` is the single exception to the English-only rule**
   for repository content (AGENTS.md).

## 1. Context

Plan r3 of the M-UX epic adds translations of the desktop interface,
starting with Brazilian Portuguese. Until now every string was an English
literal in `top-ui` and `top-app`. Translation needs a message format with
plurals and arguments, a live language switch, and a way to prove a surface
has no literal left behind before a translator sees it.

## 2. Format: Project Fluent

Fluent keeps grammar in the translation: plurals, gender and other
selectors are written by the translator per message, and the code passes
only named arguments. Messages are plain text files that review well in a
pull request, and the Rust implementation is maintained by the format's
authors.

Rejected alternatives:

- **gettext (`.po`).** Plural handling is a per-catalogue formula and the
  source string doubles as the key, so fixing an English typo invalidates
  every translation. Its tooling expects a C build chain.
- **YAML or TOML key/value files.** No plurals, selectors or argument
  formatting; each would be reinvented in code, and every grammar case
  would need a new key.
- **A hand-rolled table.** The same problems as YAML, plus a parser to own.

## 3. Crate and repository layout

- `crates/top-i18n` is a std, host-only crate outside `CORE_LAYER` and
  outside the UI closure, so it keeps the workspace MSRV (1.85) as
  `tools/arch_lint.py` requires.
- `locales/en-US/` holds `shell.ftl`, `library.ftl`, `settings.ftl`,
  `dialogs.ftl`, `options.ftl`, `errors.ftl` and `living_room.ftl`. They are
  embedded with `include_str!`: a build always carries the text it shows,
  and there is no file lookup at run time.
- A translation adds `locales/<tag>/` with the same file names and one row
  in the crate's installed-locale table (tag, endonym, review status).
- The review status is `Source`, `Reviewed` or `Preview`. The picker marks a
  `Preview` locale with a badge, and while one is active the picker tooltip
  (and the living-room Language help) says it is a machine-assisted draft.
- Each translation keeps `locales/<tag>/sources.lock`: the SHA-256 of the
  English entry every id was translated from. `tools/i18n/sync.py` reports
  missing, stale and orphan ids, writes translation batches and lints a
  translation. `locales/glossary.txt` lists do-not-translate terms and the
  per-locale glossary. A `top-i18n` unit test (the gate) checks every
  installed translation against `en-US`: structure, variables, plural
  categories, glossary, the lock and glyph coverage of the bundled fonts.

## 4. Catalogue rules

- Message ids are kebab-case and start with their surface (`settings-…`,
  `library-…`).
- Every message has an attached `# Context:` comment saying where it
  appears and how much room it has. `catalogue_problems()` enforces it,
  together with parse errors and duplicate ids, and a unit test keeps the
  shipped catalogues clean.
- Variable names are Rust identifiers (`$game_title`), because `t!` takes
  them as `key = value` pairs.
- The product name is the term `-product-name`, never translated.

## 5. Runtime model

- `LanguageSetting` is `Auto` or one installed `LocaleId`. The desktop
  stores it as the top-level `language` key of the config file: empty means
  Auto. `top-runtime` stores the string and never interprets it.
- `Auto` negotiates the first system locale (`sys-locale`) against the
  installed `Source` and `Reviewed` locales: exact tag, then language
  subtag, then `en-US`. Auto never selects `en-XA` or a `Preview`
  translation; those are opt-in, chosen explicitly in the picker.
- `LocaleSnapshot` is an immutable, reference-counted handle on the
  resolved bundles (`fluent_bundle::concurrent::FluentBundle`, so it is
  `Send + Sync`). The desktop rebuilds it only when the setting changes and
  hands it to `UiBridge::set_locale`.
- `UiBridge::run` binds the snapshot to the UI thread for the whole pass
  (`with_locale`). `t!("id", key = value)` formats against the bound
  snapshot, so one pass never mixes languages, and switching language takes
  effect on the next pass with no restart. Tests bind their own snapshot
  or use `t!(locale => "id")`.
- The fallback chain is walked bundle by bundle: the selected locale, an
  installed locale named by its bare language subtag (when different), then
  `en-US`. A message is taken whole from the first bundle that has it. An
  id found nowhere formats as itself, so the gap is visible.

## 6. Option schemas

The core's `OptionDef` labels and values are English data owned by the core,
and the core is not allowed to depend on a host crate. The UI translates them
where it draws them: `option-<key>` for a label and `option-<key>-<value>`
for a choice, falling back to the schema's English text when the catalogue
has no entry. Keys never change with the language, so saved settings and
egui widget state stay put.

## 7. Bidi isolation is off

Fluent wraps every placeable in FSI/PDI marks (U+2068/U+2069) by default.
egui 0.37 has no bidirectional layout, so the marks bring no benefit, and
they reach `AccessKit` names, exact-string test assertions and glyph
coverage checks as invisible characters. `top-i18n` turns isolation off for
every bundle. Revisit when a right-to-left locale is planned: that also needs
bidi layout in the toolkit.

## 8. Stable widget identity

egui derives some widget ids from their display text: `Window::new(title)`,
`ComboBox::from_label(label)`, `CollapsingHeader::new(text)` and
`ui.collapsing(text, …)`. A translated label would change the id and drop
the widget's state (open, scroll, selection) on a language switch. Before
any text is extracted, those widgets take explicit ids
(`Window::id`, `ComboBox::new(salt, label)`, `CollapsingHeader::id_salt`).
New code must do the same.

## 9. The `en-XA` pseudo-locale

`en-XA` formats the `en-US` catalogue with every letter accented (Latin-1 and
Latin Extended-A only, which the bundled fonts cover), bracketed and padded
by about 35%: `Settings` becomes `[Šéţţîñĝš ~~~]`. Placeables are left
intact. A literal that bypasses the catalogue stays plain ASCII and stands
out; a clipped bracket shows truncation; the padding shows layouts that
cannot take a longer translation.

It is not offered in the picker. Developers select it with
`language = "en-XA"` in the config, and tests with
`LocaleSnapshot::for_tag("en-XA")`. `top-ui` ships a pseudo-locale harness:
a failing gate per migrated surface, and a non-failing whole-app report of
untranslated `AccessKit` names and painted strings, which later cuts promote
to gates as surfaces migrate (UX-B1, UX-B2).

## 10. Consequences

- Four new direct dependencies and their transitive closure (`fluent-langneg`,
  `intl-memoizer`, `intl_pluralrules`, `type-map`, `unic-langid-impl`,
  `tinystr`, `displaydoc`) enter `NOTICE` and `Cargo.lock`.
- Every user-visible literal in `top-ui` and `top-app` moves to a catalogue
  over the following cuts; new UI text is written as `t!` from now on.
- Painted text (`painter.text`) bypasses `AccessKit`; it goes through the
  `top-ui` painted-text helper so the pseudo-locale report can see it.
