# Specs for CLI to-do app

Terminal to-do app made in rust for high performance.

Crate dependencies (maybe more is needed):

- `charmed-glow`: For pretty-printing markdown
- `clap`: For CLI argument parsing
- `directories`: To find the config directory.

The app is a simple executable `todo`, it can have settings in Window's AppData folder. The only setting would be the default text editor to open markdown files with. The default value should be `nvim` (Neovim).

When the `todo` app is started. It takes a path to a directory or a single markdown file. It will recursively load all of the markdown files in the directory or the one single markdown file.

## Domain-specific Markdown language

The markdown file has some additional, domain-specific, properties that we expect. If there is some problem parsing the file, we should output an error indicating where the problem is.

Every header in a Markdown file (Line starting with 1 to 6 '#' characters) marks the start of a TODO item. If header is level 2 or more, then it has a parent. Every markdown file should be a valid tree of TODO items. Note the file should start with an level-1 header, and you can't skip from level x to level x+2.

TODO items have a markdown body, but additionally, they can have some extra user-defined properties. These properties are defined after 0 or more blank lines of the header, should be the consecutive lines matching this regex: `\-\s([A-Za-z\_][A-Za-z0-9\_]+):\s(.+)$`. The first captured group is the name of the property and the value is the value of the property. All properties have string values.

## Query language

We use a subset of KQL (Kusto Query Language) to be able to query.

The tables are the file names (When loading two files with the same name, we put their todo items into the same table). For example, if we load `ExampleTodoFile.md`, then we can do a query like this: `ExampleTodoFile | take 10`. In case the file has special characters like spaces, in KQL we can scape them this: `['Example To-Do File'] | take 10`.

The columns in the query would be the user-defined properties for the todo items. Note all the types should be strings, and they should be an empty string by defult if the user did not define the column in the query.

In addition to the user defined properties, provide the following functions:

- `$parent`: `dynamic` property bag with all the values from the parent todo item. `null` if this is a root item.
- `$body`: string with the markdown body for the item.
- `$children`: `dynamic` array, the child to-do items, could be empty if this todo item has no children.
- `$file`: File path of the todo item.
- `$title`: Title of the todo item.

Implement all the features for querying a single table from the KQL specification: <https://learn.microsoft.com/en-us/kusto/query/kql-quick-reference?view=microsoft-fabric>. No need to implement joins or look-ups. But do implement `union`.

No need to implement any plotting. Results can be printed as CSV or JSON, depending on CLI setting flag.

## Features

- Priorities are `low`, `medium`, `high`, and `critical`. Only these values receive priority coloring.

- The optional `--where` CLI flag accepts a KQL predicate (with `=` or `==` for equality). Only matching notes and their complete ancestor chains are loaded, preserving the tree and document order. Nonmatching descendants and siblings are excluded. The filter is reapplied on reload and after editing, and also applies before `--query` runs.

- By opening the `todo` CLI application. I can see the titles of my todo items in a TUI on the terminal. I should be able to explore the items. The navigation should allow me to see only the 2 top levels of TODOs first, and then I can expand and colapse the child items. With the `Enter` key I will open the text editor (By default it is neovim, and open it into the specific line where the TODO item is). When I open close neovim I should be back to my `todo` TUI application.

- I can run a `.kql` file by passing it as a command line argument.

- I can update my default application (to other program like `notepad` , `vscode`, `nano`, etc...). We don't need to support all of them so that they open the file in the exact line with the TODO item if they don't support it.
