const WIDEST = 1600
/** The whole document can have 2 MB, with the history of each picture. */
const LARGEST = 400_000

/** A picture from the device, small enough to be a part of the page. */
export async function asAddress(file: Blob): Promise<string> {
  if (file.size <= LARGEST / 2 && /^image\/(png|jpeg|gif|webp|avif)$/.test(file.type)) return read(file)
  const picture = await createImageBitmap(file)
  for (let width = Math.min(picture.width, WIDEST); ; width = Math.round(width * 0.7)) {
    const canvas = document.createElement("canvas")
    canvas.width = width
    canvas.height = Math.round((picture.height * width) / picture.width)
    canvas.getContext("2d")?.drawImage(picture, 0, 0, canvas.width, canvas.height)
    const address = canvas.toDataURL("image/webp", 0.8)
    if (address.length < LARGEST || width < 200) return address
  }
}

function read(file: Blob): Promise<string> {
  return new Promise((done, failed) => {
    const reader = new FileReader()
    reader.onload = () => done(String(reader.result))
    reader.onerror = () => failed(reader.error ?? new Error("unreadable"))
    reader.readAsDataURL(file)
  })
}

export const pictureIn = (data: DataTransfer | null): File | undefined =>
  Array.from(data?.files ?? []).find((file) => file.type.startsWith("image/"))
