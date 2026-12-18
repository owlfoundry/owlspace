import { useSyncExternalStore } from "react";
import {
  isStandalone,
  readTitlebar,
  subscribeStandalone,
  subscribeTitlebar,
} from "./platform";

export const useStandalone = () =>
  useSyncExternalStore(subscribeStandalone, isStandalone, () => false);

export const useWindowControlsOverlay = () =>
  useSyncExternalStore(subscribeTitlebar, readTitlebar, () => undefined);
