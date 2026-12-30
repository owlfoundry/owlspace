import type { DragEvent } from "react";

export const isFileDrag = ({ dataTransfer }: DragEvent) =>
  dataTransfer.types.includes("Files");

export const leftDropTarget = ({ currentTarget, relatedTarget }: DragEvent) =>
  !(relatedTarget instanceof Node && currentTarget.contains(relatedTarget));
