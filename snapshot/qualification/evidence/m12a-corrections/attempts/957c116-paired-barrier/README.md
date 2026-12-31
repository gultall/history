Clean 957c116 host checks and process1 passed; process4 timed out in the paired
completion fixture. The pair waited for both publications while holding the first
completion condition, which could block the single reaper before its second
publication. Source fingerprints and original result/command bytes are retained.
The later trace run passed because the other child was reaped first; it does not
waive the unsafe fixture ordering. The corrected paired barrier executes outside
condition locks and passed its focused four-CPU run and Clippy.
