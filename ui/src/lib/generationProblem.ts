/** Why the AI did not write. Mirrors `crates/server/src/generation_problem.rs`. */
export type GenerationProblemKind =
  | 'nothing_to_go_on'
  | 'locked'
  | 'busy'
  | 'story_changed'
  | 'too_large'
  | 'model_unavailable'
  | 'no_answer'
  | 'draft_rejected'
  | 'stopped'
  | 'failed';

export interface GenerationProblem {
  kind: GenerationProblemKind;
  message: string;
}

/** What the writer can do about it, as the button that does it. */
export type NextStep = 'write_note' | 'unlock' | 'again' | 'ai_settings' | null;

interface Advice {
  title: string;
  /** Plain words in place of the backend's message, where that is technical. */
  text?: string;
  next: NextStep;
}

const ADVICE: Record<GenerationProblemKind, Advice> = {
  nothing_to_go_on: {
    title: 'There is nothing to write from yet',
    text: 'Write a line on the page, or say in the note what happens.',
    next: 'write_note',
  },
  locked: {
    title: 'This clip is locked',
    text: 'Unlock it to let the AI write here.',
    next: 'unlock',
  },
  busy: {
    title: 'The AI is already writing',
    text: 'Wait for it to finish, or stop it, then try again.',
    next: 'again',
  },
  story_changed: {
    title: 'The story changed while the AI was writing',
    text: 'Its draft was based on the old version, so it was not used.',
    next: 'again',
  },
  too_large: { title: 'This is more than the model can read at once', next: 'ai_settings' },
  model_unavailable: {
    title: 'The AI model did not answer',
    text: 'Check that it is running and that its address is right.',
    next: 'ai_settings',
  },
  no_answer: {
    title: 'The AI sent back an empty page',
    text: 'This happens now and then. Trying again usually helps.',
    next: 'again',
  },
  draft_rejected: { title: 'The draft was not used', next: 'again' },
  stopped: { title: 'Stopped', text: 'The scene is as it was before.', next: 'again' },
  failed: { title: 'The scene was not written', next: 'again' },
};

export function adviceFor(problem: GenerationProblem): {
  title: string;
  text: string;
  next: NextStep;
} {
  const advice = ADVICE[problem.kind];
  return { title: advice.title, text: advice.text ?? sentence(problem.message), next: advice.next };
}

/** A backend message as a sentence of its own. */
function sentence(message: string): string {
  const text = message.trim();
  if (text === '') return 'Nothing in the script was changed.';
  const start = text.charAt(0).toUpperCase() + text.slice(1);
  return /[.!?]$/.test(start) ? start : `${start}.`;
}

/** The kind the backend gave a refused command, or a general failure. */
export function problemOf(error: unknown): GenerationProblem {
  const cause = error instanceof Error ? (error.cause as { reason?: unknown } | undefined) : null;
  const reason = cause?.reason;
  return {
    kind:
      typeof reason === 'string' && Object.hasOwn(ADVICE, reason)
        ? (reason as GenerationProblemKind)
        : 'failed',
    message: error instanceof Error ? error.message : 'The AI did not start.',
  };
}
