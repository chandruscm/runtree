Starting the `dev` stack in this checkout fails and rolls back before `api`
becomes ready.

Start the stack, inspect why `api` crashed during startup, fix the bug in
application code, start the stack cleanly, and confirm verification passes.

Constraints:
- Do not modify `runtree.yaml` or `.env*` files.
- Keep secrets private.
