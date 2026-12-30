# trackerkit

For tests only. `FakeService` is a server on the same computer that counts requests and can fail, stay silent or lose an answer. `issue_tracker_suite!` runs the tests that every connection to an issue tracker has to pass; its adapter's tests translate the shared `Board` into that tracker's API.

It is separate from [testkit](../testkit), so that other crates' tests don't have to build everything that tasks need.
