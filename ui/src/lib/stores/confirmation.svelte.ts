export interface Confirmation {
  title: string;
  message: string;
  /** The button says what will happen. */
  action: string;
}

export const confirmationState = $state<{ request: Confirmation | null }>({ request: null });

let answer: ((confirmed: boolean) => void) | null = null;

/** Ask before something that cannot be undone. */
export function confirm(request: Confirmation): Promise<boolean> {
  answer?.(false);
  confirmationState.request = request;
  return new Promise((resolve) => (answer = resolve));
}

export function answerConfirmation(confirmed: boolean): void {
  confirmationState.request = null;
  answer?.(confirmed);
  answer = null;
}
