# Automations

TODO(scaffold): what Automations is for a DSP, and the data it shows, in a few lines. Write down any rule that
isn't obvious from the code.

- **Switch:** `automations`, off for every DSP until the platform owner switches it on.
- **Permissions:** `automations.view`. Only owners hold them until a role grants them.
- **API:** `GET /api/dsp/automations`, behind `automations.view`.
- **Data:** `automations_items`, in each DSP's own database.
- **Page:** Automations, in a DSP's sidebar.
