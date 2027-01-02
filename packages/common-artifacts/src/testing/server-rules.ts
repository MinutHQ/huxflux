import type { ServerKit } from "./server-kit.ts"

/** What a rule needs in addition, and what a runner says if it's missing. */
export const NEEDS = {
  push: 'The server doesn\'t offer "push".',
  public: 'The server doesn\'t offer "public".',
  comments: 'The server doesn\'t offer "comments".',
  data: 'The server doesn\'t offer "data".',
  oauth: 'The server doesn\'t offer "oauth".',
  someoneElse: "There is no second person.",
  share: "The tests got no function to share an artifact.",
  makePublic: "The tests got no function to make an artifact public.",
}
export type Need = keyof typeof NEEDS

export interface Rule {
  needs?: Need[]
  run(kit: ServerKit): Promise<void>
}
export type Rules = Record<string, Rule>
