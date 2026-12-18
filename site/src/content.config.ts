import { defineCollection } from "astro:content";
import { glob } from "astro/loaders";
import { z } from "astro/zod";

const guides = defineCollection({
  loader: glob({ base: "./src/content/guides", pattern: "**/*.md" }),
  schema: z.object({
    title: z.string().min(1),
    description: z.string().min(1),
    tableLabel: z.string().min(1).optional(),
    publishedDate: z.iso.date(),
    updatedDate: z.iso.date().optional(),
  }),
});

export const collections = { guides };
