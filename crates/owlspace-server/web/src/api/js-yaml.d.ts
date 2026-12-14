// This application only needs YAML values as unknown data with the core schema.
declare module "js-yaml" {
  export const CORE_SCHEMA: object;
  export function load(_source: string, _options: { schema: object }): unknown;
}
