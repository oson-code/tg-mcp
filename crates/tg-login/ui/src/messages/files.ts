// Files chosen to be sent.

export type SendAs = 'photo' | 'video' | 'animation' | 'audio' | 'file';

export interface Chosen {
  key: number;
  file: File;
  as: SendAs;
  // A picture to recognise it by, for pictures and videos.
  preview: string | null;
  w: number;
  h: number;
  duration: number;
}

/** Telegram refuses larger photos; they go as files. */
const PHOTO_LIMIT = 10 * 1024 * 1024;

function kindOf(file: File): SendAs {
  if (/^image\/(jpeg|png|webp)$/.test(file.type)) return file.size > PHOTO_LIMIT ? 'file' : 'photo';
  if (file.type === 'image/gif') return 'animation';
  if (file.type === 'video/mp4') return 'video';
  if (/^audio\/(mpeg|mp3|mp4|x-m4a|m4a|ogg|flac)$/.test(file.type)) return 'audio';
  return 'file';
}

/** Size and length of a video or a song, as far as this browser can read it. */
function measure(url: string, tag: 'video' | 'audio') {
  return new Promise<{ w: number; h: number; duration: number }>((resolve) => {
    const element = document.createElement(tag);
    const done = () =>
      resolve({
        w: element instanceof HTMLVideoElement ? element.videoWidth : 0,
        h: element instanceof HTMLVideoElement ? element.videoHeight : 0,
        duration: Number.isFinite(element.duration) ? element.duration : 0,
      });
    element.preload = 'metadata';
    element.onloadedmetadata = done;
    element.onerror = done;
    setTimeout(done, 4000);
    element.src = url;
  });
}

let next = 0;

export async function choose(files: Iterable<File>): Promise<Chosen[]> {
  return Promise.all(
    [...files].map(async (file) => {
      const as = kindOf(file);
      const visual = as === 'photo' || as === 'video' || as === 'animation';
      const url = visual || as === 'audio' ? URL.createObjectURL(file) : null;
      const size =
        url && (as === 'video' || as === 'audio')
          ? await measure(url, as)
          : { w: 0, h: 0, duration: 0 };
      if (url && !visual) URL.revokeObjectURL(url);
      next += 1;
      return { key: next, file, as, preview: visual ? url : null, ...size };
    }),
  );
}

export function release(chosen: Chosen[]) {
  for (const c of chosen) if (c.preview) URL.revokeObjectURL(c.preview);
}
