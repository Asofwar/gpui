gpui: Scroll `uniform_list` and `list` with less work per frame when their rows have no ids.
Rows that stay in view keep their layout, and only the rows that enter are measured.
