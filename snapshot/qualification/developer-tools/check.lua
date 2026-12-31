local numbers = {15, 18, 13}
local sum = 0
for _, number in ipairs(numbers) do
    sum = sum + number
end
assert(sum == 46)
print("M46D Lua bytecode PASS")
