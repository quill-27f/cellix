# ledger

A household ledger kept in `ledger.json` (or the file `LEDGER` names).

```sh
python3 -m ledger.cli add 2026-12-01 "Rent" -950.00
python3 -m ledger.cli list
python3 -m ledger.cli total
python3 -m unittest discover -s tests
```

The bank's CSV export looks like `sample-export.csv`.
