const characters = new Intl.Segmenter(undefined, { granularity: "grapheme" });

export const truncateCharacters = (text: string, limit: number) => {
  let remaining = limit;
  for (const { index } of characters.segment(text)) {
    if (remaining === 0) return text.slice(0, index);
    remaining -= 1;
  }
  return text;
};

const encoder = new TextEncoder();

export const truncateUtf8 = (text: string, limit: number) => {
  if (encoder.encode(text).byteLength <= limit) return text;
  const ellipsis = "…";
  let remaining = limit - encoder.encode(ellipsis).byteLength;
  for (const { segment, index } of characters.segment(text)) {
    remaining -= encoder.encode(segment).byteLength;
    if (remaining < 0) return text.slice(0, index) + ellipsis;
  }
  return text;
};
