export function isComposingKey(event: {
  nativeEvent: { isComposing: boolean };
  keyCode: number;
}) {
  return event.nativeEvent.isComposing || event.keyCode === 229;
}
