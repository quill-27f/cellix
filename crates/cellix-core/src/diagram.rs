//! Source templates for the diagram menu.

/// What a new diagram starts as: its name, its fence's language and its source.
pub const TEMPLATES: [(&str, &str, &str); 9] = [
    (
        "Flowchart",
        "mermaid",
        "flowchart LR\n  A[Start] --> B{Decide}\n  B -->|Yes| C[Do it]\n  B -->|No| D[Stop]",
    ),
    (
        "Sequence",
        "mermaid",
        "sequenceDiagram\n  You->>Agent: Ask\n  Agent-->>You: Answer",
    ),
    (
        "Class",
        "mermaid",
        "classDiagram\n  class Model {\n    +forward(x)\n  }\n  Model <|-- Transformer",
    ),
    (
        "State",
        "mermaid",
        "stateDiagram-v2\n  [*] --> Draft\n  Draft --> Review\n  Review --> [*]",
    ),
    (
        "Entity Relationship",
        "mermaid",
        "erDiagram\n  AUTHOR ||--o{ PAPER : writes",
    ),
    (
        "Gantt",
        "mermaid",
        "gantt\n  title Plan\n  section Work\n  Draft :a1, 2026-01-01, 14d\n  Review :after a1, 7d",
    ),
    (
        "Pie",
        "mermaid",
        "pie title Share\n  \"A\" : 60\n  \"B\" : 40",
    ),
    (
        "Mind Map",
        "mermaid",
        "mindmap\n  root((Topic))\n    First\n    Second",
    ),
    ("Graph", "dot", "digraph {\n  a -> b\n  b -> c\n}"),
];
