import type { FillItem, FillPreview, FillRun } from '$lib/fillTypes.js';
import { adviceFor } from '$lib/generationProblem.js';
import { fillCounts } from '$lib/stores/fillRun.svelte.js';

export function scenes(count: number): string {
  return count === 1 ? '1 scene' : `${count} scenes`;
}

/** How a run ended, in one or two sentences. */
export function fillSummary(run: FillRun): string {
  const { written, total, notWritten } = fillCounts(run);
  const wrote = written === 0 ? 'No scene was written' : `The AI wrote ${scenes(written)}`;
  switch (run.state) {
    case 'running':
      return `${written} of ${total} written`;
    case 'stopped':
      return written === 0
        ? 'Stopped. No scene was finished, so nothing changed.'
        : `Stopped. ${wrote} and kept ${written === 1 ? 'it' : 'them'}.`;
    case 'halted': {
      const last = run.items.findLast((item) => item.state === 'failed')?.problem;
      return `${wrote}, then it could not go on. ${last ? `${adviceFor(last).title}.` : ''}`.trim();
    }
    case 'finished':
      return notWritten.length === 0
        ? `${wrote}.`
        : `${wrote}. ${notWritten.length} ${notWritten.length === 1 ? 'was' : 'were'} not written.`;
  }
}

export function itemStatus(item: FillItem, run: FillRun): string {
  switch (item.state) {
    case 'waiting':
      return run.state === 'running' ? 'Waiting' : 'Not reached';
    case 'writing':
      return 'Writing now';
    case 'written':
      return 'Written';
    case 'skipped':
      // The backend says these in a word or two about the scene itself.
      return `Skipped. ${item.problem?.message ?? ''}`.trim();
    case 'failed':
      return item.problem ? `${adviceFor(item.problem).title}.` : 'Not written.';
  }
}

/** The button says how much it will do. */
export function fillAction(preview: FillPreview, aroundMyLines: boolean): string {
  const count = preview.ready.length + (aroundMyLines ? preview.with_my_lines.length : 0);
  return count === 0 ? 'Write the scenes' : `Write ${scenes(count)}`;
}
