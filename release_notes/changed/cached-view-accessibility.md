gpui: Cached views are now reused while assistive technology is connected.
Before, a connected screen reader made a window render all of its cached
views again in every frame. A cached view that has not changed now keeps its
accessibility nodes and its listeners for accessibility actions. If a cached
view reads state that GPUI doesn't track, call `cx.notify()` when that state
changes, as you need to without a screen reader.
