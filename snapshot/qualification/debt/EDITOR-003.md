# EDITOR-003 — Find opens an executable in Editor and shows error -84

**Resolution verified on the M40e review candidate.** In the installed Find window, explicitly opening /bin/bitblast once with Editor displayed a readable UTF-8 diagnostic. Find also opened a known UTF-8 result successfully. [Independent review](../../MILESTONE_REVIEW.md#2-independent-validation)

## Reproduction

1. Open **Menu → Find → Files or Folders…**.
2. Set **Start in** to `/` and **Name pattern** to `bitblast`, then choose
   **Find**.
3. Select the Bitblast executable and click **Edit**. The report named the
   result `/bin/binblast`. The checked M34d image ships `/bin/bitblast`.

**Reported result.** Editor opens and reports `Open failed (-84)`.

**Expected result.** Explain that Editor can open UTF-8 text and that the
selected file cannot be opened as text. Ordinary UTF-8 results should still
open through **Edit**.

## Initial diagnosis

Find offers **Edit** for regular files and passes the selected path to Editor.
Editor loads the file as UTF-8 and returns `-84` (EILSEQ) when validation
fails. The shipped Bitblast executable is an ELF binary whose bytes fail
UTF-8 validation. The failure is consistent with the reported error. The
Find-to-Editor interaction has not been independently reproduced.
[Find action contract](../../docs/M34c-IMPLEMENTATION.md) ·
[Editor UTF-8 validation](../../payloads/editor_buffer.rs#L141)

Verify the fix by repeating the report with the shipped executable and
opening a known UTF-8 text file from Find.
