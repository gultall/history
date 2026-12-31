// Build in Gultall with clang lua-host.c -llua -o lua-host.
#include <stdio.h>
#include <string.h>
#include <lua/lua.h>
#include <lua/lauxlib.h>
#include <lua/lualib.h>

static int initialize(lua_State *L) {
    luaL_openlibs(L);
    if (luaL_loadfilex(L, "handlers.lua", "t") != LUA_OK)
        return lua_error(L);
    lua_call(L, 0, 0);
    return 0;
}

// Protect the lookup and event allocation as well as the actual script call.
static int dispatch(lua_State *L) {
    const char *name = luaL_checkstring(L, 1);
    if (lua_getglobal(L, name) != LUA_TFUNCTION)
        return luaL_error(L, "missing handler %s", name);
    lua_createtable(L, 0, 2);
    lua_pushliteral(L, "save");
    lua_setfield(L, -2, "control");
    lua_pushvalue(L, 2);
    lua_setfield(L, -2, "document");
    lua_call(L, 1, 1);
    return 1;
}

static int demo(lua_State *L) {
    initialize(L);
    for (int document = 1; document <= 3; ++document) {
        lua_pushcfunction(L, dispatch);
        lua_pushliteral(L, "on_click");
        lua_pushinteger(L, document);
        int status = lua_pcall(L, 2, 1, 0);
        if (document == 2) {
            if (status != LUA_ERRRUN || lua_type(L, -1) != LUA_TSTRING ||
                strcmp(lua_tostring(L, -1), "handlers.lua:5: read-only document"))
                return luaL_error(L, "unexpected error or missing source location");
            puts(lua_tostring(L, -1));
        } else {
            if (status != LUA_OK)
                return lua_error(L);
            if (!lua_isinteger(L, -1) || lua_tointeger(L, -1) != document)
                return luaL_error(L, "bad handler result");
        }
        lua_pop(L, 1);
    }
    return 0;
}

int main(void) {
    lua_State *L = luaL_newstate();
    if (!L)
        return 1;
    lua_pushcfunction(L, demo);
    int status = lua_pcall(L, 0, 0, 0);
    if (status != LUA_OK)
        fprintf(stderr, "%s\n", lua_type(L, -1) == LUA_TSTRING ?
                lua_tostring(L, -1) : "non-string Lua error");
    lua_close(L);
    return status == LUA_OK ? 0 : 1;
}
