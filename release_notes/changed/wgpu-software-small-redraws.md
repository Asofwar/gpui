gpui_renderer_wgpu: Without a GPU, draw separate small changes of a window in one
pass and clear the depth only where they are. Every one of them used to clear the
depth of the whole window.
