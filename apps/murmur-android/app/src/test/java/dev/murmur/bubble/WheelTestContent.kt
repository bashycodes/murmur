package dev.murmur.bubble

/** Tests' shorthand: the built-ins in the default Carousel order (D168), then [plugins]. */
fun wheel(command: Boolean, translate: Boolean, plugins: List<WheelItem.Plugin>, selection: dev.murmur.command.SelectionRead.Selection? = null) =
    WheelContent(listOfNotNull(WheelItem.ReadAloud, WheelItem.Command.takeIf { command }, WheelItem.Translate.takeIf { translate }) + plugins, selection)
