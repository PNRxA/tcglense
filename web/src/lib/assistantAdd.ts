// The one wording for "add cards by reading their numbers to your AI assistant": the homepage's
// assistant tile and the scan page's card all say it from here.
//
// What is ours: `search_cards` resolves a set code and collector number to that exact printing,
// and `add_cards` tells the assistant to show the exact cards and wait for a yes. Listening is
// the assistant app's, never TCGLense's, and not every app does it: keep the copy to "in an AI
// assistant app with voice".

/** What to say. Its two cards are the ones McpAssistantDemo answers with; change them together. */
export const ASSISTANT_ADD_EXAMPLE = 'Add C21 263, two of them, and CMR 297 in foil.'

export const ASSISTANT_ADD_TITLE = 'Add cards by voice'

export const ASSISTANT_ADD_HOW =
  'Read out set codes and collector numbers in an AI assistant app with voice: it finds the exact printings and adds them to your collection.'

export const ASSISTANT_ADD_CONFIRMS =
  'It is told to show you the exact cards and wait for your yes before adding.'
