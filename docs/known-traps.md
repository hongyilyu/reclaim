# Known traps

A throwaway prototype was reviewed on 2026-12-24, and the review found the cases below. Most were reproduced on temporary repositories by the reviewer who reported them. The second, independent check was stopped before it finished, so treat each one as a test to write, not as proven.

**The rule that covers most of them:** when the app can't fully check something, it is your call and never suggested. Prefer that over extra code for rare cases.

## Offering to delete the wrong thing

1. **Something else lives inside the folder.** A worktree or another repository can sit inside `target/`, `build/` or another worktree. Removing the outer folder would take it along.
2. **The path was reused.** Git still lists a worktree at a path where a different repository now lives. Check that the folder links back to the repository being judged. Copying a repository with `cp -a` causes the same mix-up.
3. **Submodules.** Commits, stashes, edits and `.env` files inside a submodule disappear with the worktree, while `git status` outside looks clean.
4. **Hidden edits.** `git status` doesn't report files marked `assume-unchanged` or `skip-worktree`, a repository created inside a tracked folder, or folders it couldn't read. It still exits with 0. `git ls-files -v` shows the marks.
5. **Ignored doesn't mean replaceable.** `build`, `out`, `dist` and `.wrangler` can hold real data. A `target` folder is Cargo's only if it has Cargo's `CACHEDIR.TAG`.
6. **"Missing" worktrees may still exist.** They can have been moved, be on a drive that isn't mounted, or be unreadable. Forgetting one also deletes its staged work.
7. **Commits outside any branch.** A detached worktree can hold the only copy of a commit, in its own log or refs.

## Calling a branch merged when it isn't

8. **`git patch-id` ignores whitespace and position.** An indentation fix in Python, or the same edit in a different YAML block, looks identical to a commit that landed.
9. **User settings change the diff.** `diff.submodule`, `diff.ignoreSubmodules` and `diff.suppressBlankEmpty` can each hide changes or break the comparison. Set them explicitly.
10. **Several merge bases.** Plain `git merge-base` returns only one, which can hide unmerged work.
11. **Reverts.** A squash merge that was reverted, a change being landed again, and work that was committed and then reverted on its own branch all look finished.
12. **The wrong default branch.** The remote may not be called `origin`, and `origin/HEAD` can be out of date after a rename.
13. **The wrong pull request.** A branch created from `origin/main` tracks `main`, and a fork can have a pull request with the same branch name. Match the exact commit first. Clear `GH_REPO` and `GIT_DIR` before calling `gh`.

## Reporting the wrong size

14. **Hard links and clones.** Worktrees and package caches can share the same files. Adding folder sizes counts them more than once. A clone has a link count of 1, so the link check doesn't see it. Plain `cp` and Rust's `fs::copy` make clones on this machine, and they hid 57 GiB of double counting. `/tmp` can't hold clones here, so tests for them need a folder on the real disk.
15. **Git folders in unusual places.** Bare clones with worktrees inside, `--separate-git-dir` and copied repositories were counted twice or missed.
16. **A scan root that is a symbolic link.** The prototype found nothing and reported success. This is common, because a home folder can be a link.
17. **`git check-ignore` stops at submodules.** Everything after that path was silently dropped.

## Failing quietly

18. **An empty or failed scan replaced the last good one.** A mistyped path, an unmounted drive or an old Git version all looked like "nothing to clean up".
19. **Warnings must reach every output,** including JSON. Paths that aren't valid UTF-8 broke the JSON.
20. **Scanning must not change anything.** `git status` can run filters such as Git LFS, which write into the repository. Partial clones can download files. With a split index, `git status` updates the time of the `sharedindex` file even when `GIT_OPTIONAL_LOCKS` is 0. An old `sharedindex` file can stay behind when the index is no longer split, so its presence proves nothing. The names of the index's extensions do. With a sparse index, Git writes the folders that the index leaves out, and with `index.sparse` it does that for any other index too. A command that writes objects, such as `git merge-tree --write-tree`, changes a repository even if it writes somewhere else and only borrows the repository's objects. When an object exists already, Git sets the time of its file, or of the pack it is in, to now. So compare work only with commands that read.
21. **Time limits must cover helper processes.** Killing only `git` left its helpers holding the output open, and the scan hung.
22. **Two copies starting at once** raced while creating the database.

## Found by the plan check

A second check, also on 2026-12-24, measured the owner's disk and reread the prototype's review.

23. **What a removal frees can change without any file changing.** Clearing one copy of a clone leaves the other's timestamps as they were. A copy the scan couldn't open also keeps the bytes in use, while the app would promise them. A selection isn't the sum of its parts either.
24. **A new worktree looks merged.** It has no commits of its own yet, so nothing in it is missing from the default branch.
25. **An `.env` that isn't a copy.** The app compared it with the main checkout's and found them equal, because one was a link to the other. Another selected step can also delete the only other copy.
26. **Filters hide content.** A clean filter such as `nbstripout` makes a changed file look unchanged.
27. **Totals that count twice or go below zero.** Selecting a worktree and its own build output counted the build output twice, and a subtraction that underflowed showed a repository as 9 million TB.
28. **Opening a file that isn't our database.** The prototype changed its permissions and added tables to it.
29. **Folders a user can't remove.** Some folders in a home folder aren't writable, or belong to root. Check before offering them.
30. **Something may be running there.** A build, a server or an agent can be using a worktree or a `target` folder.
