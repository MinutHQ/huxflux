/**
 * Where one file is stored. The key is new for each upload, so deleting an old file can never hit a new one with the
 * same content.
 */
export interface FileRef {
  /** Yours, from the space. Keep the files of different scopes apart. */
  scope: string
  /** 32 lowercase hexadecimal digits. */
  key: string
}

export interface StoredFile extends FileRef {
  sha256: string
  size: number
}

export interface ByteRange {
  offset: number
  length: number
}

/**
 * Only keeps bytes, such as in a bucket or a folder. It decides nothing: who may have a file, and whether it's
 * complete, is in the `ArtifactStore`.
 */
export interface FileStore {
  /**
   * Saves the whole stream. If the stream fails, such as for a wrong hash, this must fail too. What is left of the
   * file doesn't matter, because nobody reads it and `delete` follows.
   *
   * `size` is missing if the sender didn't say it. Otherwise the stream has exactly this many bytes, or fails. A
   * storage that has to know the size first, such as S3, then needs up to `limits.fileBytes` of memory to collect it.
   */
  put(file: FileRef, body: ReadableStream<Uint8Array>, size?: number): Promise<void>
  /** `null` if there is no such file. The range is always inside the file. */
  get(file: FileRef, range?: ByteRange): Promise<ReadableStream<Uint8Array> | null>
  /** Deleting something that isn't there is a success. */
  delete(file: FileRef): Promise<void>
}
