gpui: Use less memory for decoded GIF and WebP animations. Blocks of pixels with
few colors are kept as palette indices, and blocks that repeat between frames
are kept once. Animations with many colors, such as video, save less.
`RenderImage::as_bytes` expands a frame on its first call and keeps those pixels
until the image is dropped.
