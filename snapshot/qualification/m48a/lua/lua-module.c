#include <lua/lua.h>

int luaopen_example(lua_State *L) {
    lua_pushinteger(L, 48);
    return 1;
}
