export type ImageMimeType = "image/png" | "image/jpeg" | "image/gif" | "image/webp";

export type ViewMode = "edit" | "preview";

export type HostMessage =
  | { type: "setDocument"; documentId: string; text: string; missingLinks: string[] }
  | { type: "setMissingLinks"; documentId: string; titles: string[] }
  | { type: "setMode"; mode: ViewMode }
  | { type: "insertText"; documentId: string; text: string }
  | { type: "imageStored"; documentId: string; requestId: string; sha256: string }
  | { type: "imageFailed"; documentId: string; requestId: string }
  | { type: "flush"; requestId: string }
  | { type: "focus" };

export type IslandMessage =
  | { type: "change"; documentId: string; text: string }
  | { type: "flushed"; requestId: string; documentId: string | null }
  | {
      type: "storeImage";
      documentId: string;
      requestId: string;
      fileName: string;
      mimeType: ImageMimeType;
      dataBase64: string;
    }
  | { type: "openLink"; documentId: string; title: string }
  | { type: "openExternal"; documentId: string; url: string };

export type CardCommand =
  | { type: "showCard"; question: string; answer: string | null }
  | { type: "showDraft"; sides: string[] }
  | { type: "hideCard" };

export type FrameCommand = HostMessage | CardCommand | { type: "setTextSize"; pixels: number };

export type FrameMessage =
  | IslandMessage
  | { type: "ready" }
  | { type: "key"; key: string; shift: boolean }
  | { type: "cardKey"; key: string }
  | { type: "presence"; active: boolean };
