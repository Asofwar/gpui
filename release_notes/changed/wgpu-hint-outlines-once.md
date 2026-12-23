gpui_renderer_wgpu: On Linux, text at a new font size is drawn faster. The
hinted outline of a glyph is now kept and used for all of its subpixel
positions. The kept outlines take about 300 KB for Latin text.
