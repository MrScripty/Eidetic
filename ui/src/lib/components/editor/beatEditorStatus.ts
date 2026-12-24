export function beatContentStatusLabel(status: string): string {
  switch (status) {
    case 'Empty':
      return 'Empty';
    case 'NotesOnly':
      return 'Has a note';
    case 'Generating':
      return 'AI is writing';
    case 'HasContent':
      return 'Has content';
    default:
      return status;
  }
}
