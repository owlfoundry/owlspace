export const LABEL_SWATCHES = {
  slate: "#64748B",
  teal: "#0D9488",
  blue: "#2563EB",
  indigo: "#4F46E5",
  violet: "#9333EA",
  pink: "#DB2777",
  crimson: "#DC2626",
  orange: "#EA580C",
  amber: "#D97706",
  emerald: "#16A34A",
} as const;

export type LabelSwatch = keyof typeof LABEL_SWATCHES;

function hsl(hex: string) {
  const red = Number.parseInt(hex.slice(1, 3), 16) / 255;
  const green = Number.parseInt(hex.slice(3, 5), 16) / 255;
  const blue = Number.parseInt(hex.slice(5, 7), 16) / 255;
  const max = Math.max(red, green, blue);
  const min = Math.min(red, green, blue);
  const chroma = max - min;
  const lightness = (max + min) / 2;
  if (!chroma) return { hue: 0, saturation: 0, chroma };
  const sector =
    max === red
      ? (green - blue) / chroma
      : max === green
        ? (blue - red) / chroma + 2
        : (red - green) / chroma + 4;
  return {
    hue: (sector * 60 + 360) % 360,
    saturation: chroma / (1 - Math.abs(2 * lightness - 1)),
    chroma,
  };
}

const presets = Object.entries(LABEL_SWATCHES).map(([name, hex]) => ({
  name: name as LabelSwatch,
  hex,
  hue: hsl(hex).hue,
}));

export function validLabelHex(hex: string): boolean {
  return /^#[\dA-F]{6}$/i.test(hex);
}

/** Preserve stored colors; select a safe presentation bucket, not a replacement hex. */
export function labelSwatch(hex: string): LabelSwatch {
  if (!validLabelHex(hex)) return "slate";
  const exact = presets.find((preset) => preset.hex === hex.toUpperCase());
  if (exact) return exact.name;
  const { hue, saturation, chroma } = hsl(hex);
  // Gray and near-white/near-black signals should stay visually neutral.
  if (saturation < 0.2 || chroma < 0.09) return "slate";
  let nearest: LabelSwatch = "slate";
  let distance = Infinity;
  for (const preset of presets) {
    if (preset.name === "slate") continue;
    const difference = Math.abs(hue - preset.hue);
    const circular = Math.min(difference, 360 - difference);
    if (circular < distance) {
      distance = circular;
      nearest = preset.name;
    }
  }
  return nearest;
}
