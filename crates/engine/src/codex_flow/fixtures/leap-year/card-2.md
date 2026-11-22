Claude review of card leap-year (tip 6669d5e):

C1 (confirmed, spec error on Claude's side): the card's "divisible by 4" rule is wrong for the Gregorian calendar.
Evidence: `is_leap_year(1900)` returns True; 1900 was not a leap year. 2000 was.
Fix: use the Gregorian rule (divisible by 4, except centuries, unless divisible by 400).
Keep the existing 2024/2023 tests, and add `1900` (False) and `2000` (True). Update the docstring.
Acceptance: `/usr/bin/python3 -m unittest -q` passes.
