# ncpath documentation

ncpath is in an **experimental stage**: the output format is versioned
(`version: 1`) but may still change before 1.0. See the
[roadmap](../ROADMAP.md).

| document | read it to |
|---|---|
| [Usage](usage.md) | run the tool on Windows, Linux or WASI and put it in a pipeline |
| [Output format](output-format.md) | read the JSON or NDJSON in a simulator |
| [Settings](settings.md) | describe your machine, control and thresholds |
| [Skipped blocks](skipped-blocks.md) | understand why a block was not built and what ncpath tracks |
| [Macro variables](macros.md) | know which macro values ncpath computes and which it leaves unknown |
| [Kinematics](kinematics.md) | know the conventions and add a new machine type |
| [Architecture](architecture.md) | find your way around the source |
| [Demo](../demo/README.md) | see the output in a browser |

## The principle

**Reliability over completeness.** A simulator that shows a wrong path is worse
than one that shows a gap. ncpath therefore:

- tracks axis positions itself and never guesses one it has lost;
- builds a block only when the geometry is exact for the settings given;
- reports every block that could have moved the machine but was not built, with
  a machine-readable reason;
- refuses settings with unknown fields or values that make no sense, and names
  the field;
- keeps every machine- and control-specific value in the settings, not in the
  code.
