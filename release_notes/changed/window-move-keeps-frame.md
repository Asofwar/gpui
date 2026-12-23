gpui: Moving a window no longer redraws its content. The window is still
redrawn after a move if drawing read its bounds or the pointer position, if
the pointer is now over other elements, or if the window is on another
display. Views that show the window's position in another way, for example from
a value stored earlier, should call `cx.notify()` in
`Context::observe_window_bounds`.
