# state-centric-reasoning

LLM reasoning as explicit, verified state transitions (SLSC / SCCR).
Start with `slsc/brief.md`, then `slsc/ROADMAP.md`.

Split on 2026-12-11 from `Thundercok/structured-multi-step-reasoning` with history.
Commit hashes differ here; the original preregistration commits and timestamps remain in that repository.

- Data (not in git): `data/fantom/fantom_v1.json`, `data/opentom/opentom.json`.
- Tests: `python -m pytest -q tests`.
- Phase 4 (OpenToM): the 2026-12 Kaggle run saved base outputs only, then failed on a torchao version error.
