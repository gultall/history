# M39b corrective qualification — R39B-01 and R39B-02

Runtime commit `7079cab99ed8bb18f585741d285b7e26ba74ac92` on `milestone_39b_dev` resolves both blocking findings from the M39b independent review (`696c0b2b`):

- **R39B-01:** Guarded the file-mode sidebar hit test with `self.mode != Mode::Directory` (and fixed the `current_place` row offset underflow in file mode) so directory-mode clicks across the full rendered tree row width—including folder labels, ancestor rows, scrolled rows, and varying depths—map to the actual rendered `Action::Root`, `Action::Home`, `Action::Ancestor`, and `Action::Row` targets.
- **R39B-02:** Updated `Picker::event` to process `WINDOW_RESET`, `WINDOW_CONFIGURE`, `WINDOW_LOCK_STATE`, and modifier `WINDOW_KEY` events before routing to the overwrite confirmation message, cleared `pressed` across confirmation transitions, and forwarded `WINDOW_LOCK_STATE` and modifier `WINDOW_KEY` events in `payloads/file_ui/modal.rs` while an action is pending.

## Evidence

- [Find Browse showing `beta`](find-browse-beta.png) · [Find search result after clicking `beta` label](find-selected-beta.png)
- [Editor overwrite confirmation with Shift held on submit](editor-shift-overwrite.png) · [Editor saved as `lower.txt` after releasing Shift during confirmation](editor-shift-saved.png)
- [File Manager Copy To folder tree (`backup` label click)](manager-copy.png)
- [Kernel splash (`Milestone 39b`)](version.png) · [`fetch` (`0.39.2`)](fetch.txt) · [`/sys/summary` (`0.39.2`)](sys-summary.json)
- [Image fingerprints](images.sha256)
- [Boot-time summary](boot-summary.json) · [Individual boot records](boot-runs.tar.gz)

## Executed commands

- `just test-ui` (14 tests, including 3 new regression tests verified to fail against `696c0b2b` and pass after `7079cab9`)
- `just fmt`, `just lint`, `git diff --check master..HEAD`
- `just test-window-policy test-file-manager test-editor-buffer test-paint test-font-viewer test-json-editor`
- `python3 tools/ponderosa.py build --system --system-image build/m39b-fixup-system.img`
- `python3 tools/qualify_m39b.py build/m39b-fixup-system.img build/m39a-fixup6-installed/boot.img build/m39b-fixup-guest --accel kvm` (all 7 workflows passed)
- `python3 tools/qualify_boot_time.py build/m39b-matched-m39a-reference/boot.img build/m39b-fixup-installed/boot.img build/m39b-fixup-boot-time --reference-commit 0e28ad039a5f46e7bebd8df2a9fb7e89cb869b5d --candidate-commit 7079cab99ed8bb18f585741d285b7e26ba74ac92 --accel kvm` (M39a median 9,300.1 ms, candidate median 9,301.1 ms, delta +1.0 ms / +0.01%, within threshold)
