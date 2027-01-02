// Packs files as Vercel wants them. The format is ustar, which has 512 bytes before each file.
import { promisify } from "node:util";
import { gzip } from "node:zlib";

export interface Packed {
  name: string;
  content: Buffer;
  /** Such as 0o600. */
  mode: number;
}

const BLOCK = 512;

function header({ name, content, mode }: Packed): Buffer {
  const block = Buffer.alloc(BLOCK);
  if (Buffer.byteLength(name) > 100) throw new Error(`The name ${name} is too long.`);
  const octal = (value: number, length: number) => `${value.toString(8).padStart(length - 1, "0")}\0`;
  block.write(name, 0);
  block.write(octal(mode, 8), 100);
  block.write(octal(content.length, 12), 124);
  block.write(octal(Math.floor(Date.now() / 1000), 12), 136);
  block.write("        0", 148);
  block.write("ustar\x0000", 257);
  const sum = block.reduce((total, byte) => total + byte, 0);
  block.write(`${sum.toString(8).padStart(6, "0")}\0 `, 148);
  return block;
}

export async function pack(files: Packed[]): Promise<Buffer> {
  const parts = files.flatMap((file) => {
    const rest = (BLOCK - (file.content.length % BLOCK)) % BLOCK;
    return [header(file), file.content, Buffer.alloc(rest)];
  });
  return promisify(gzip)(Buffer.concat([...parts, Buffer.alloc(2 * BLOCK)]), { level: 1 });
}
