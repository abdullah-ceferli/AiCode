# AICode for Visual Studio Code

Install the local `aicode-language-1.7.0.vsix` with **Extensions → … → Install from VSIX** or run `code --install-extension ./aicode-language-1.7.0.vsix`. Open a text file such as `examples/pricing/items.ai`. The status bar should show **AICode**. If an existing editor still says Plain Text, click its language name and select AICode. The extension associates the `.ai` suffix with source code. Adobe Illustrator also uses this suffix.

Error handling, optional values, task operations, traits, interfaces, generic parameters, visibility modifiers, classes, methods, shared types, structs, enums, aliases, field access, constructors, function declarations, return annotations, constants, types, operations, strings, comments, numbers, booleans and function calls use the active theme. Press Ctrl+/ to toggle a comment. Type `try`, `optional`, `async`, `spawn`, `trait`, `interface`, `generic`, `class`, `impl`, `ctor`, `type`, `enum`, `struct`, `make`, `fn`, `const`, `each`, `fetch`, `if`, `object`, `map` or `query`, then Ctrl+Space to select a snippet. Tab moves through its fields.

Type `std-` and press Ctrl+Space to browse the 31 standard library snippets. For example, `std-stats-mean` inserts `call stats.mean xs` with the argument selected. Run `aicode add DIR std:stats` in an initialized project to link that package. The snippets assume default aliases and leave project files unchanged.

The extension contains only language definitions. Run the compiler separately to check or execute a program. Rebuild the VSIX with `python vscode-aicode/package.py` from the repository root.
