export const cardTitleLimit = 512;
export const boardViewNameLimit = 128;
export const labelDescriptionLimit = 2_000;
export const commentBodyLimit = 1024 * 1024;

export const scalarCount = (value: string) => Array.from(value).length;
export const utf8Size = (value: string) =>
  new TextEncoder().encode(value).length;
