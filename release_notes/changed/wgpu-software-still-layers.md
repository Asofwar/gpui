gpui_renderer_wgpu: Without a GPU, windows on X11 and Wayland draw a wallpaper
that stays the same only once and copy it in later frames. This takes one more
texture of the window's size.
