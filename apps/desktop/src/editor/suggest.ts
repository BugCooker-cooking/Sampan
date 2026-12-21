// The list of suggestions. It looks the same in every language.

import { autocompletion, type Completion, type CompletionSource } from "@codemirror/autocomplete";
import type { Extension } from "@codemirror/state";
import { type Sign, signElement } from "../signs";

export interface Suggested extends Completion {
  sign: Sign;
}

type Options = Omit<NonNullable<Parameters<typeof autocompletion>[0]>, "override" | "icons" | "addToOptions">;

export const suggestions = (sources: readonly CompletionSource[], options: Options = {}): Extension =>
  autocompletion({
    activateOnTypingDelay: 40,
    maxRenderedOptions: 80,
    ...options,
    override: sources,
    icons: false,
    addToOptions: [
      {
        position: 10,
        render: (option) => signElement((option as Suggested).sign),
      },
    ],
  });
