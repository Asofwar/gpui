gpui: While assistive technology is connected, a frame now only passes the
accessibility nodes of the views that rendered again to the platform's
accessibility adapter, not the whole tree. `PlatformWindow::a11y_tree_update`
takes a function that builds the update. Custom platform implementations should
pass it on with `adapter.update_if_active(tree_update)`. They must not call it
if the adapter doesn't take the update, because GPUI won't send those nodes
again.
