import type { CollectionConfig } from "payload"

// The collection of the hydo example: a note with a unique name and two text fields that
// clients change independently.
export const Notes: CollectionConfig = {
  slug: "notes",
  admin: {
    useAsTitle: "name",
  },
  fields: [
    { name: "name", type: "text", required: true, unique: true },
    { name: "body", type: "text" },
    { name: "tag", type: "text" },
  ],
}
