import type { components } from "../generated/browser-api";

export const minimalSavedViewDefinition = {
  filters: { assignee_mode: "me" },
  display: { sort_by: "card_number" },
} satisfies components["schemas"]["SavedViewDefinition"];
