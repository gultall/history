# Editor grammars

- C comes from [TextMate's c.tmbundle at 80c8e886](https://github.com/textmate/c.tmbundle/blob/80c8e886b67227096a56aca6b92fe1587f76d603/Syntaxes/C.plist).
  The grammar is converted from plist to JSON with Python's standard
  `plistlib` and `json`, preserving its pattern order and regular expressions.
  [Upstream redistribution terms](https://github.com/textmate/c.tmbundle/blob/80c8e886b67227096a56aca6b92fe1587f76d603/README.mdown) are in [LICENSE-C](LICENSE-C).
- JSON comes from [VS Code 1.96.4](https://github.com/microsoft/vscode/blob/1.96.4/extensions/json/syntaxes/JSON.tmLanguage.json).
  The grammar credits the [upstream project](https://github.com/microsoft/vscode-JSON.tmLanguage/tree/9bd83f1c252b375e957203f21793316203f61f70).
  The upstream and VS Code MIT notices are in [LICENSE-JSON](LICENSE-JSON)
  and [LICENSE-VSCODE](LICENSE-VSCODE).
- Lua comes from [VS Code 1.96.4](https://github.com/microsoft/vscode/blob/1.96.4/extensions/lua/syntaxes/lua.tmLanguage.json).
  The grammar credits the [upstream Lua bundle](https://github.com/sumneko/lua.tmbundle/tree/1483add845ebfb3e1e631fe372603e5fed2cdd42).
  The MIT notices are in [LICENSE-LUA](LICENSE-LUA) and
  [LICENSE-VSCODE](LICENSE-VSCODE).
