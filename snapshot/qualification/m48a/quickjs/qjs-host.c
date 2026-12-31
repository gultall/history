// Build in Gultall with clang qjs-host.c -lquickjs -o qjs-host.
#include <quickjs.h>
#include <stdio.h>
#include <string.h>

static int invoke(JSContext *ctx, JSValue handler, int number) {
    JSValue event = JS_NewObject(ctx);
    if (JS_IsException(event))
        return 1;
    if (JS_SetPropertyStr(ctx, event, "document", JS_NewInt32(ctx, number)) < 0) {
        JS_FreeValue(ctx, event);
        return 1;
    }
    JSValue result = JS_Call(ctx, handler, JS_UNDEFINED, 1, &event);
    JS_FreeValue(ctx, event);
    int failed = 1;
    if (JS_IsException(result)) {
        JSValue error = JS_GetException(ctx);
        JSValue stack = JS_GetPropertyStr(ctx, error, "stack");
        if (!JS_IsException(stack)) {
            const char *text = JS_ToCString(ctx, stack);
            if (text && number == 2 && strstr(text, "handlers.js:2:")) {
                puts(text);
                failed = 0;
            }
            JS_FreeCString(ctx, text);
        }
        JS_FreeValue(ctx, stack);
        JS_FreeValue(ctx, error);
    } else {
        int32_t actual;
        failed = number == 2 || !JS_IsNumber(result) || JS_ToInt32(ctx, &actual, result)
                 || actual != number;
    }
    JS_FreeValue(ctx, result);
    return failed;
}

int main(void) {
    static const char script[] =
        "function onClick(event) {\n"
        "    if (event.document === 2) throw Error('read-only document');\n"
        "    return event.document;\n"
        "}\n";
    JSRuntime *rt = JS_NewRuntime();
    if (!rt)
        return 1;
    JSContext *ctx = JS_NewContext(rt);
    int failed = 1;
    if (ctx) {
        JSValue result = JS_Eval(ctx, script, sizeof(script) - 1, "handlers.js", JS_EVAL_TYPE_GLOBAL);
        if (!JS_IsException(result)) {
            JSValue global = JS_GetGlobalObject(ctx);
            JSValue handler = JS_GetPropertyStr(ctx, global, "onClick");
            failed = !JS_IsFunction(ctx, handler) || invoke(ctx, handler, 1)
                     || invoke(ctx, handler, 2) || invoke(ctx, handler, 3);
            JS_FreeValue(ctx, handler);
            JS_FreeValue(ctx, global);
        }
        JS_FreeValue(ctx, result);
        JS_FreeContext(ctx);
    }
    JS_FreeRuntime(rt);
    return failed;
}
