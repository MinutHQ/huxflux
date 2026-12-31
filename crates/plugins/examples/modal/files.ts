// Modal forgets the files of a sandbox that ended, except for an image of them. The newest has a name of its own here.
import {
  ExecutionError,
  InvalidError,
  NotFoundError,
  SnapshotCreationError,
  TimeoutError,
  type Image,
  type ModalClient,
  type Sandbox,
} from "modal";

import { Problem } from "./problems.ts";

/** As the hub knows it: everything else was done. */
const LOST = "files_lost";

/** The files of one sandbox. They can hold a sign-in that the user made in there, so no other one ever gets them. */
export interface Files {
  modal: ModalClient;
  newest: string;
  /** Only while it is being replaced, so that it is deleted in the end whatever happens in between. */
  older: string;
}

/** Modal takes at most 63 characters, so the hub's mark has no room. No other sandbox has the same ID. */
export const files = (modal: ModalClient, id: string): Files => ({
  modal,
  newest: `huxflux-files-${id}`,
  older: `huxflux-older-files-${id}`,
});

export const isLost = (error: unknown): error is Problem => error instanceof Problem && error.kind === LOST;

export async function newest({ modal, newest: name }: Files): Promise<Image | undefined> {
  return named(modal, name);
}

/** The older files go only once the new ones are safe. Can be repeated wherever an earlier try ended. */
export async function keep(at: Files, ended: Sandbox, patienceMs: number): Promise<void> {
  const image = await left(ended, patienceMs);
  if (!image) return;
  await clear(at);
  const before = await newest(at);
  if (before?.imageId === image.imageId) return;
  if (before) await before.publish(at.older);
  await image.publish(at.newest);
  await clear(at);
}

/** Also those that were never given a name. */
export async function forget(at: Files, ended: Sandbox | undefined, patienceMs: number): Promise<void> {
  try {
    const image = ended && (await left(ended, patienceMs));
    if (image) await drop(at.modal, image);
  } catch (error) {
    if (!isLost(error)) throw error;
  }
  for (const name of [at.newest, at.older]) {
    const image = await named(at.modal, name);
    if (image) await drop(at.modal, image);
  }
}

async function clear(at: Files): Promise<void> {
  const [older, latest] = [await named(at.modal, at.older), await newest(at)];
  if (older && older.imageId !== latest?.imageId) await drop(at.modal, older);
}

async function named(modal: ModalClient, name: string): Promise<Image | undefined> {
  try {
    return await modal.images.fromName(name);
  } catch (error) {
    if (error instanceof NotFoundError) return undefined;
    throw error;
  }
}

async function drop(modal: ModalClient, image: Image): Promise<void> {
  try {
    await modal.images.delete(image.imageId);
  } catch (error) {
    // The name of a deleted one can still be there.
    if (!(error instanceof NotFoundError)) throw error;
  }
}

/** What this one had when it ended. */
async function left(ended: Sandbox, patienceMs: number): Promise<Image | undefined> {
  try {
    return await ended.experimentalGetExitSnapshot({ timeoutMs: Math.max(patienceMs, 0) });
  } catch (error) {
    // It was made before this plugin kept any files.
    if (error instanceof InvalidError) return undefined;
    if (error instanceof TimeoutError) throw new Problem("Modal still saves the files of the sandbox.");
    if (error instanceof SnapshotCreationError || error instanceof ExecutionError) {
      const why = "Modal could not keep the files of the last run. Only those from the stop before it are there.";
      throw new Problem(why, LOST);
    }
    throw error;
  }
}
