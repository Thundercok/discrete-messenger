# State-Centric Reasoning

Research on LLM reasoning as explicit, verified state transitions (SLSC / SCCR), rather than relying only on free-form token sequences.

This repository contains the SLSC implementation and research record, plus the early SCCR research brief. These are related directions, not interchangeable names for a completed system.

## Start here

1. [SLSC research roadmap](slsc/ROADMAP.md) — phases, experimental setups, results, and current next steps.
2. [SCCR research brief](slsc/brief.md) — a separate proposed runtime architecture and open research questions.
3. [Formal specification and runtime](slsc/) — implementation and specification artifacts.

## Current status

- **SLSC Phases 1–3b:** recorded as completed in the roadmap, with preregistrations and sealed-test results linked there.
- **Phase 4:** planned. The December 2026 OpenToM Kaggle run saved base outputs but failed later in the pipeline on a torchao version error; it is not a completed generalization result.
- **SCCR:** research brief only. The brief treats the model as provisional and calls for literature review, formal specification, and a minimal prototype before a full agent framework.
- **Evidence boundary:** the roadmap reports positive metric movements, but the preregistered primary comparisons are marked not_distinguishable. Do not summarize these experiments as statistically established performance gains.

## Environment

The current requirements pin the MLX stack alongside scientific and test dependencies:

~~~bash
git clone https://github.com/Thundercok/state-centric-reasoning.git
cd state-centric-reasoning
python3 -m venv .venv
source .venv/bin/activate
python -m pip install --upgrade pip
python -m pip install -r requirements.txt
python -m pytest -q tests
~~~

The declared MLX / MLX-LM dependencies target Apple Silicon. The repository also records Kaggle runs using Qwen3-8B on 2×T4 GPUs; those experiment environments are not reproduced by the local requirements file alone. Dataset files used by the experiments are not stored in this repository:

- data/fantom/fantom_v1.json
- data/opentom/opentom.json

Obtain the datasets separately and follow the linked phase preregistrations before attempting to reproduce reported results.

## Repository history

Split on 2026-12-11 from [structured-multi-step-reasoning](https://github.com/Thundercok/structured-multi-step-reasoning) with history. Commit hashes differ in this repository; the original preregistration commits and timestamps remain in the source repository.

## Reproducibility

For any result, record the exact commit, dataset version, model/checkpoint, inference or training configuration, hardware, and evaluation script. A passing unit-test suite validates local code paths; it does not reproduce the reported benchmark results.
