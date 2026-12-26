# Sources of the public sample statements

All files were copied on 2026-12-27 from the commit named, without any changes. Each folder holds the
licence file of its source. The expected results in `testdata/expected/public/` are our own work.

## openstatement

- Source: https://github.com/yuvraj-ships/Openstatement, commit `7870347fcb7288d512f608fdfbf756636c83c73e`
- Files: `apps/web/public/samples/*.pdf` and `packages/core/test/fixtures/protected.pdf`
- Licence: MIT, `openstatement/LICENSE`
- Invented: the README says the test suite "generates PDFs from fictional banks" and that the same PDFs are
  the samples in the app. It calls the files in `test/fixtures` "synthetic statements". Each sample page
  says "This is a synthetic sample statement. All names and numbers are fictional."
- The README doesn't give the password of `protected.pdf`, so its content is not checked here.

## bank-statement-pdf-parser

- Source: https://github.com/AyonPal/bank-statement-pdf-parser, commit `c781b5fd41126dedc124dd9e5bc80016038bea5b`
- Files: `samples/pdfs/*.pdf`
- Licence: MIT, `bank-statement-pdf-parser/LICENSE`
- Invented: the README says "All sample PDFs in this repository are synthetic." Each page says so too.

## statement-to-ofx

- Source: https://github.com/1359484419/statement-to-ofx, commit `7abd40d359b760550a50fd4fcfd37bc797cd749d`
- Files: `test/fixtures/generated/*`
- Licence: MIT, `statement-to-ofx/LICENSE`
- Invented: the README calls them "generated fixtures with known ground truth", made by a script of the project.
- Left out: the ten CSV files in `test/fixtures/csv2ofx/`. They come from another project, and their origin
  isn't documented.

## bank-statement-csv-spec

- Source: https://github.com/ConvertMyStatements/Bank-Statement-CSV-Spec, commit `af93237a1fb93dacaa0a78a66a56104f4b4174a9`
- Files: `samples/edge-cases/*.csv`
- Licence: Creative Commons Attribution 4.0 (CC BY 4.0), `bank-statement-csv-spec/LICENSE-SAMPLES`,
  full text: https://creativecommons.org/licenses/by/4.0/legalcode
- Credit: [ConvertMyStatements](https://www.convertmystatements.com/). No changes were made.
- Invented: the README calls them "validator stress tests" and says that samples are described by templates.
  It doesn't say in plain words that they are invented. The content shows it: ids like `EDGE-DUP-001`,
  notes like "Should be debit", at most two rows in a file, and no name or account number.
