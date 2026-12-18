// Populate the sidebar
//
// This is a script, and not included directly in the page, to control the total size of the book.
// The TOC contains an entry for each page, so if each page includes a copy of the TOC,
// the total size of the page becomes O(n**2).
class MDBookSidebarScrollbox extends HTMLElement {
    constructor() {
        super();
    }
    connectedCallback() {
        this.innerHTML = '<ol class="chapter"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="index.html">The Apollo Runtime Testing Framework</a></span></li><li class="chapter-item "><li class="part-title">User Documentation</li></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="explanation/index.html"><strong aria-hidden="true">1.</strong> Understanding RTF</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="explanation/overview.html"><strong aria-hidden="true">1.1.</strong> Overview</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="explanation/testing-with-rtf.html"><strong aria-hidden="true">1.2.</strong> Where RTF fits in your test suite</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/index.html"><strong aria-hidden="true">2.</strong> Tutorials</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/hello-world.html"><strong aria-hidden="true">2.1.</strong> Hello, world!</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/test-plans/index.html"><strong aria-hidden="true">2.2.</strong> Writing test plans</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/test-plans/writing-a-test-plan.html"><strong aria-hidden="true">2.2.1.</strong> Writing a test plan</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/test-plans/writing-a-scenario.html"><strong aria-hidden="true">2.2.2.</strong> Writing a scenario</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/test-plans/writing-an-environment.html"><strong aria-hidden="true">2.2.3.</strong> Writing an environment</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/test-plans/using-file-providers.html"><strong aria-hidden="true">2.2.4.</strong> Using file providers</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/running-with-the-orchestrator/index.html"><strong aria-hidden="true">2.3.</strong> Running with the Orchestrator</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/running-with-the-orchestrator/making-your-test-plan-orchestrator-ready.html"><strong aria-hidden="true">2.3.1.</strong> Making your test plan Orchestrator-ready</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/running-with-the-orchestrator/running-and-fetching-results.html"><strong aria-hidden="true">2.3.2.</strong> Running and fetching results</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/custom-providers/index.html"><strong aria-hidden="true">2.4.</strong> Writing custom providers</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/custom-providers/writing-a-custom-provider-definition.html"><strong aria-hidden="true">2.4.1.</strong> Writing a custom provider definition</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/custom-providers/using-a-custom-provider.html"><strong aria-hidden="true">2.4.2.</strong> Using a custom provider</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/script-test-plans/index.html"><strong aria-hidden="true">2.5.</strong> Writing script based test plans</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/script-test-plans/writing-a-test-plan.html"><strong aria-hidden="true">2.5.1.</strong> Writing a test plan</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/script-test-plans/writing-a-command.html"><strong aria-hidden="true">2.5.2.</strong> Writing a command</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="tutorials/script-test-plans/using-variables-and-overrides.html"><strong aria-hidden="true">2.5.3.</strong> Using variables and overrides</a></span></li></ol></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="howto/index.html"><strong aria-hidden="true">3.</strong> How-to guides</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="howto/cookbook.html"><strong aria-hidden="true">3.1.</strong> RTF Cookbook</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="howto/troubleshooting.html"><strong aria-hidden="true">3.2.</strong> Troubleshooting</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="howto/creating-a-test-plan.html"><strong aria-hidden="true">3.3.</strong> Creating a test plan with rtf new</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="howto/shell-completions.html"><strong aria-hidden="true">3.4.</strong> Generating CLI shell completions</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="howto/json-schemas.html"><strong aria-hidden="true">3.5.</strong> Generating JSON Schemas</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="howto/orchestrator/getting-set-up.html"><strong aria-hidden="true">3.6.</strong> Getting set up with the Orchestrator</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="howto/orchestrator/known-test-plans.html"><strong aria-hidden="true">3.7.</strong> Registering and managing Known Test Plans</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="howto/orchestrator/orchestrator-ui.html"><strong aria-hidden="true">3.8.</strong> Working with the Orchestrator UI</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/index.html"><strong aria-hidden="true">4.</strong> Reference</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/framework/index.html"><strong aria-hidden="true">4.1.</strong> Framework</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/framework/test-plans.html"><strong aria-hidden="true">4.1.1.</strong> Test Plans</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/framework/environments.html"><strong aria-hidden="true">4.1.2.</strong> Environments</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/framework/scenarios.html"><strong aria-hidden="true">4.1.3.</strong> Scenarios</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/framework/command-providers.html"><strong aria-hidden="true">4.1.4.</strong> Command providers</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/framework/file-providers.html"><strong aria-hidden="true">4.1.5.</strong> File providers</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/framework/custom-providers.html"><strong aria-hidden="true">4.1.6.</strong> Custom providers</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/orchestrator/index.html"><strong aria-hidden="true">4.2.</strong> Orchestrator</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/orchestrator/rtf-remote.html"><strong aria-hidden="true">4.2.1.</strong> Using rtf remote</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/orchestrator/workload-pools.html"><strong aria-hidden="true">4.2.2.</strong> Workload Pools</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/orchestrator/limits-permissions-and-concepts.html"><strong aria-hidden="true">4.2.3.</strong> Limits, permissions, and concepts</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/orchestrator/known-test-plan-configuration.html"><strong aria-hidden="true">4.2.4.</strong> Known Test Plan configuration</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/orchestrator/internal-processes.html"><strong aria-hidden="true">4.2.5.</strong> Orchestrator internal processes</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/cli-help.html"><strong aria-hidden="true">4.3.</strong> CLI reference</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="reference/glossary.html"><strong aria-hidden="true">4.4.</strong> Glossary</a></span></li></ol><li class="chapter-item "><li class="part-title">Developer Documentation</li></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/explanation/index.html"><strong aria-hidden="true">5.</strong> Understanding RTF and the Orchestrator</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/explanation/concepts-and-architecture.html"><strong aria-hidden="true">5.1.</strong> Concepts and Architecture</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/explanation/logging-philosophy.html"><strong aria-hidden="true">5.2.</strong> Logging Philosophy</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/explanation/context.html"><strong aria-hidden="true">5.3.</strong> Use of IO in Providers</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/explanation/cli-design/index.html"><strong aria-hidden="true">5.4.</strong> CLI Design</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/explanation/cli-design/plumbing-vs-porcelain.html"><strong aria-hidden="true">5.4.1.</strong> Plumbing vs Porcelain</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/explanation/cli-design/no-built-in-magic.html"><strong aria-hidden="true">5.4.2.</strong> No Built-in Magic</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/explanation/orchestrator-versioning.html"><strong aria-hidden="true">5.5.</strong> Orchestrator Helm Chart Versioning</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/explanation/orchestrator-api-versioning.html"><strong aria-hidden="true">5.6.</strong> Orchestrator API Versioning</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/howto/index.html"><strong aria-hidden="true">6.</strong> How-to Guides</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/howto/pr-checks.html"><strong aria-hidden="true">6.1.</strong> PR Checks</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/howto/run-rtf-orchestrator-tests.html"><strong aria-hidden="true">6.2.</strong> Run rtf-orchestrator tests</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/howto/run-coverage-reports.html"><strong aria-hidden="true">6.3.</strong> Run a test coverage report</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/howto/update-trybuild-stderr-files.html"><strong aria-hidden="true">6.4.</strong> Update trybuild .stderr files</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/index.html"><strong aria-hidden="true">7.</strong> Reference</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/code-style-and-idioms.html"><strong aria-hidden="true">7.1.</strong> Code style and idioms</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/style-guide.html"><strong aria-hidden="true">7.2.</strong> Style Guide</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/error-handling.html"><strong aria-hidden="true">7.3.</strong> Error Handling</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/logging.html"><strong aria-hidden="true">7.4.</strong> Logging Reference</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/parsing-config-files.html"><strong aria-hidden="true">7.5.</strong> Parsing Config Files</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/config-traits.html"><strong aria-hidden="true">7.6.</strong> Config Traits</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/global-flags.html"><strong aria-hidden="true">7.7.</strong> Global Flags</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/index.html"><strong aria-hidden="true">7.8.</strong> Testing</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/unit-tests.html"><strong aria-hidden="true">7.8.1.</strong> Unit tests</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/cli-tests.html"><strong aria-hidden="true">7.8.2.</strong> CLI integration tests</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/http-tests.html"><strong aria-hidden="true">7.8.3.</strong> HTTP API integration tests</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/proc-macro-tests.html"><strong aria-hidden="true">7.8.4.</strong> Proc macro tests</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/crates/rtf-config.html"><strong aria-hidden="true">7.8.5.</strong> rtf-config</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/crates/rtf-core.html"><strong aria-hidden="true">7.8.6.</strong> rtf-core</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/crates/rtf-integrations.html"><strong aria-hidden="true">7.8.7.</strong> rtf-integrations</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/crates/rtf-derive.html"><strong aria-hidden="true">7.8.8.</strong> rtf-derive</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/crates/rtf-cli.html"><strong aria-hidden="true">7.8.9.</strong> rtf-cli</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/crates/rtf-orchestrator.html"><strong aria-hidden="true">7.8.10.</strong> rtf-orchestrator</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/testing/crates/rtf-orchestrator-cli.html"><strong aria-hidden="true">7.8.11.</strong> rtf-orchestrator-cli</a></span></li></ol><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/data-structures/index.html"><strong aria-hidden="true">7.9.</strong> Data Structures</a><a class="chapter-fold-toggle"><div>❱</div></a></span><ol class="section"><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/data-structures/fields.html"><strong aria-hidden="true">7.9.1.</strong> Templating Fields</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/data-structures/file-providers.html"><strong aria-hidden="true">7.9.2.</strong> File Providers</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/data-structures/command-providers.html"><strong aria-hidden="true">7.9.3.</strong> Command Providers</a></span></li><li class="chapter-item "><span class="chapter-link-wrapper"><a href="developer/reference/data-structures/config-files.html"><strong aria-hidden="true">7.9.4.</strong> Config File Formats</a></span></li></ol></li></ol></li></ol>';
        // Set the current, active page, and reveal it if it's hidden
        let current_page = document.location.href.toString().split('#')[0].split('?')[0];
        if (current_page.endsWith('/')) {
            current_page += 'index.html';
        }
        const links = Array.prototype.slice.call(this.querySelectorAll('a'));
        const l = links.length;
        for (let i = 0; i < l; ++i) {
            const link = links[i];
            const href = link.getAttribute('href');
            if (href && !href.startsWith('#') && !/^(?:[a-z+]+:)?\/\//.test(href)) {
                link.href = path_to_root + href;
            }
            // The 'index' page is supposed to alias the first chapter in the book.
            // Check both with and without the '.html' suffix to be robust against pretty URLs
            if (link.href.replace(/\.html$/, '') === current_page.replace(/\.html$/, '')
                || i === 0
                && path_to_root === ''
                && current_page.endsWith('/index.html')) {
                link.classList.add('active');
                let parent = link.parentElement;
                while (parent) {
                    if (parent.tagName === 'LI' && parent.classList.contains('chapter-item')) {
                        parent.classList.add('expanded');
                    }
                    parent = parent.parentElement;
                }
            }
        }
        // Track and set sidebar scroll position
        this.addEventListener('click', e => {
            if (e.target.tagName === 'A') {
                const clientRect = e.target.getBoundingClientRect();
                const sidebarRect = this.getBoundingClientRect();
                sessionStorage.setItem('sidebar-scroll-offset', clientRect.top - sidebarRect.top);
            }
        }, { passive: true });
        const sidebarScrollOffset = sessionStorage.getItem('sidebar-scroll-offset');
        sessionStorage.removeItem('sidebar-scroll-offset');
        if (sidebarScrollOffset !== null) {
            // preserve sidebar scroll position when navigating via links within sidebar
            const activeSection = this.querySelector('.active');
            if (activeSection) {
                const clientRect = activeSection.getBoundingClientRect();
                const sidebarRect = this.getBoundingClientRect();
                const currentOffset = clientRect.top - sidebarRect.top;
                this.scrollTop += currentOffset - parseFloat(sidebarScrollOffset);
            }
        } else {
            // scroll sidebar to current active section when navigating via
            // 'next/previous chapter' buttons
            const activeSection = document.querySelector('#mdbook-sidebar .active');
            if (activeSection) {
                activeSection.scrollIntoView({ block: 'center' });
            }
        }
        // Toggle buttons
        const sidebarAnchorToggles = document.querySelectorAll('.chapter-fold-toggle');
        function toggleSection(ev) {
            ev.currentTarget.parentElement.parentElement.classList.toggle('expanded');
        }
        Array.from(sidebarAnchorToggles).forEach(el => {
            el.addEventListener('click', toggleSection);
        });
    }
}
window.customElements.define('mdbook-sidebar-scrollbox', MDBookSidebarScrollbox);


// ---------------------------------------------------------------------------
// Support for dynamically adding headers to the sidebar.

(function() {
    // This is used to detect which direction the page has scrolled since the
    // last scroll event.
    let lastKnownScrollPosition = 0;
    // This is the threshold in px from the top of the screen where it will
    // consider a header the "current" header when scrolling down.
    const defaultDownThreshold = 150;
    // Same as defaultDownThreshold, except when scrolling up.
    const defaultUpThreshold = 300;
    // The threshold is a virtual horizontal line on the screen where it
    // considers the "current" header to be above the line. The threshold is
    // modified dynamically to handle headers that are near the bottom of the
    // screen, and to slightly offset the behavior when scrolling up vs down.
    let threshold = defaultDownThreshold;
    // This is used to disable updates while scrolling. This is needed when
    // clicking the header in the sidebar, which triggers a scroll event. It
    // is somewhat finicky to detect when the scroll has finished, so this
    // uses a relatively dumb system of disabling scroll updates for a short
    // time after the click.
    let disableScroll = false;
    // Array of header elements on the page.
    let headers;
    // Array of li elements that are initially collapsed headers in the sidebar.
    // I'm not sure why eslint seems to have a false positive here.
    // eslint-disable-next-line prefer-const
    let headerToggles = [];
    // This is a debugging tool for the threshold which you can enable in the console.
    let thresholdDebug = false;

    // Updates the threshold based on the scroll position.
    function updateThreshold() {
        const scrollTop = window.pageYOffset || document.documentElement.scrollTop;
        const windowHeight = window.innerHeight;
        const documentHeight = document.documentElement.scrollHeight;

        // The number of pixels below the viewport, at most documentHeight.
        // This is used to push the threshold down to the bottom of the page
        // as the user scrolls towards the bottom.
        const pixelsBelow = Math.max(0, documentHeight - (scrollTop + windowHeight));
        // The number of pixels above the viewport, at least defaultDownThreshold.
        // Similar to pixelsBelow, this is used to push the threshold back towards
        // the top when reaching the top of the page.
        const pixelsAbove = Math.max(0, defaultDownThreshold - scrollTop);
        // How much the threshold should be offset once it gets close to the
        // bottom of the page.
        const bottomAdd = Math.max(0, windowHeight - pixelsBelow - defaultDownThreshold);
        let adjustedBottomAdd = bottomAdd;

        // Adjusts bottomAdd for a small document. The calculation above
        // assumes the document is at least twice the windowheight in size. If
        // it is less than that, then bottomAdd needs to be shrunk
        // proportional to the difference in size.
        if (documentHeight < windowHeight * 2) {
            const maxPixelsBelow = documentHeight - windowHeight;
            const t = 1 - pixelsBelow / Math.max(1, maxPixelsBelow);
            const clamp = Math.max(0, Math.min(1, t));
            adjustedBottomAdd *= clamp;
        }

        let scrollingDown = true;
        if (scrollTop < lastKnownScrollPosition) {
            scrollingDown = false;
        }

        if (scrollingDown) {
            // When scrolling down, move the threshold up towards the default
            // downwards threshold position. If near the bottom of the page,
            // adjustedBottomAdd will offset the threshold towards the bottom
            // of the page.
            const amountScrolledDown = scrollTop - lastKnownScrollPosition;
            const adjustedDefault = defaultDownThreshold + adjustedBottomAdd;
            threshold = Math.max(adjustedDefault, threshold - amountScrolledDown);
        } else {
            // When scrolling up, move the threshold down towards the default
            // upwards threshold position. If near the bottom of the page,
            // quickly transition the threshold back up where it normally
            // belongs.
            const amountScrolledUp = lastKnownScrollPosition - scrollTop;
            const adjustedDefault = defaultUpThreshold - pixelsAbove
                + Math.max(0, adjustedBottomAdd - defaultDownThreshold);
            threshold = Math.min(adjustedDefault, threshold + amountScrolledUp);
        }

        if (documentHeight <= windowHeight) {
            threshold = 0;
        }

        if (thresholdDebug) {
            const id = 'mdbook-threshold-debug-data';
            let data = document.getElementById(id);
            if (data === null) {
                data = document.createElement('div');
                data.id = id;
                data.style.cssText = `
                    position: fixed;
                    top: 50px;
                    right: 10px;
                    background-color: 0xeeeeee;
                    z-index: 9999;
                    pointer-events: none;
                `;
                document.body.appendChild(data);
            }
            data.innerHTML = `
                <table>
                  <tr><td>documentHeight</td><td>${documentHeight.toFixed(1)}</td></tr>
                  <tr><td>windowHeight</td><td>${windowHeight.toFixed(1)}</td></tr>
                  <tr><td>scrollTop</td><td>${scrollTop.toFixed(1)}</td></tr>
                  <tr><td>pixelsAbove</td><td>${pixelsAbove.toFixed(1)}</td></tr>
                  <tr><td>pixelsBelow</td><td>${pixelsBelow.toFixed(1)}</td></tr>
                  <tr><td>bottomAdd</td><td>${bottomAdd.toFixed(1)}</td></tr>
                  <tr><td>adjustedBottomAdd</td><td>${adjustedBottomAdd.toFixed(1)}</td></tr>
                  <tr><td>scrollingDown</td><td>${scrollingDown}</td></tr>
                  <tr><td>threshold</td><td>${threshold.toFixed(1)}</td></tr>
                </table>
            `;
            drawDebugLine();
        }

        lastKnownScrollPosition = scrollTop;
    }

    function drawDebugLine() {
        if (!document.body) {
            return;
        }
        const id = 'mdbook-threshold-debug-line';
        const existingLine = document.getElementById(id);
        if (existingLine) {
            existingLine.remove();
        }
        const line = document.createElement('div');
        line.id = id;
        line.style.cssText = `
            position: fixed;
            top: ${threshold}px;
            left: 0;
            width: 100vw;
            height: 2px;
            background-color: red;
            z-index: 9999;
            pointer-events: none;
        `;
        document.body.appendChild(line);
    }

    function mdbookEnableThresholdDebug() {
        thresholdDebug = true;
        updateThreshold();
        drawDebugLine();
    }

    window.mdbookEnableThresholdDebug = mdbookEnableThresholdDebug;

    // Updates which headers in the sidebar should be expanded. If the current
    // header is inside a collapsed group, then it, and all its parents should
    // be expanded.
    function updateHeaderExpanded(currentA) {
        // Add expanded to all header-item li ancestors.
        let current = currentA.parentElement;
        while (current) {
            if (current.tagName === 'LI' && current.classList.contains('header-item')) {
                current.classList.add('expanded');
            }
            current = current.parentElement;
        }
    }

    // Updates which header is marked as the "current" header in the sidebar.
    // This is done with a virtual Y threshold, where headers at or below
    // that line will be considered the current one.
    function updateCurrentHeader() {
        if (!headers || !headers.length) {
            return;
        }

        // Reset the classes, which will be rebuilt below.
        const els = document.getElementsByClassName('current-header');
        for (const el of els) {
            el.classList.remove('current-header');
        }
        for (const toggle of headerToggles) {
            toggle.classList.remove('expanded');
        }

        // Find the last header that is above the threshold.
        let lastHeader = null;
        for (const header of headers) {
            const rect = header.getBoundingClientRect();
            if (rect.top <= threshold) {
                lastHeader = header;
            } else {
                break;
            }
        }
        if (lastHeader === null) {
            lastHeader = headers[0];
            const rect = lastHeader.getBoundingClientRect();
            const windowHeight = window.innerHeight;
            if (rect.top >= windowHeight) {
                return;
            }
        }

        // Get the anchor in the summary.
        const href = '#' + lastHeader.id;
        const a = [...document.querySelectorAll('.header-in-summary')]
            .find(element => element.getAttribute('href') === href);
        if (!a) {
            return;
        }

        a.classList.add('current-header');

        updateHeaderExpanded(a);
    }

    // Updates which header is "current" based on the threshold line.
    function reloadCurrentHeader() {
        if (disableScroll) {
            return;
        }
        updateThreshold();
        updateCurrentHeader();
    }


    // When clicking on a header in the sidebar, this adjusts the threshold so
    // that it is located next to the header. This is so that header becomes
    // "current".
    function headerThresholdClick(event) {
        // See disableScroll description why this is done.
        disableScroll = true;
        setTimeout(() => {
            disableScroll = false;
        }, 100);
        // requestAnimationFrame is used to delay the update of the "current"
        // header until after the scroll is done, and the header is in the new
        // position.
        requestAnimationFrame(() => {
            requestAnimationFrame(() => {
                // Closest is needed because if it has child elements like <code>.
                const a = event.target.closest('a');
                const href = a.getAttribute('href');
                const targetId = href.substring(1);
                const targetElement = document.getElementById(targetId);
                if (targetElement) {
                    threshold = targetElement.getBoundingClientRect().bottom;
                    updateCurrentHeader();
                }
            });
        });
    }

    // Takes the nodes from the given head and copies them over to the
    // destination, along with some filtering.
    function filterHeader(source, dest) {
        const clone = source.cloneNode(true);
        clone.querySelectorAll('mark').forEach(mark => {
            mark.replaceWith(...mark.childNodes);
        });
        dest.append(...clone.childNodes);
    }

    // Scans page for headers and adds them to the sidebar.
    document.addEventListener('DOMContentLoaded', function() {
        const activeSection = document.querySelector('#mdbook-sidebar .active');
        if (activeSection === null) {
            return;
        }

        const main = document.getElementsByTagName('main')[0];
        headers = Array.from(main.querySelectorAll('h2, h3, h4, h5, h6'))
            .filter(h => h.id !== '' && h.children.length && h.children[0].tagName === 'A');

        if (headers.length === 0) {
            return;
        }

        // Build a tree of headers in the sidebar.

        const stack = [];

        const firstLevel = parseInt(headers[0].tagName.charAt(1));
        for (let i = 1; i < firstLevel; i++) {
            const ol = document.createElement('ol');
            ol.classList.add('section');
            if (stack.length > 0) {
                stack[stack.length - 1].ol.appendChild(ol);
            }
            stack.push({level: i + 1, ol: ol});
        }

        // The level where it will start folding deeply nested headers.
        const foldLevel = 3;

        for (let i = 0; i < headers.length; i++) {
            const header = headers[i];
            const level = parseInt(header.tagName.charAt(1));

            const currentLevel = stack[stack.length - 1].level;
            if (level > currentLevel) {
                // Begin nesting to this level.
                for (let nextLevel = currentLevel + 1; nextLevel <= level; nextLevel++) {
                    const ol = document.createElement('ol');
                    ol.classList.add('section');
                    const last = stack[stack.length - 1];
                    const lastChild = last.ol.lastChild;
                    // Handle the case where jumping more than one nesting
                    // level, which doesn't have a list item to place this new
                    // list inside of.
                    if (lastChild) {
                        lastChild.appendChild(ol);
                    } else {
                        last.ol.appendChild(ol);
                    }
                    stack.push({level: nextLevel, ol: ol});
                }
            } else if (level < currentLevel) {
                while (stack.length > 1 && stack[stack.length - 1].level > level) {
                    stack.pop();
                }
            }

            const li = document.createElement('li');
            li.classList.add('header-item');
            li.classList.add('expanded');
            if (level < foldLevel) {
                li.classList.add('expanded');
            }
            const span = document.createElement('span');
            span.classList.add('chapter-link-wrapper');
            const a = document.createElement('a');
            span.appendChild(a);
            a.href = '#' + header.id;
            a.classList.add('header-in-summary');
            filterHeader(header.children[0], a);
            a.addEventListener('click', headerThresholdClick);
            const nextHeader = headers[i + 1];
            if (nextHeader !== undefined) {
                const nextLevel = parseInt(nextHeader.tagName.charAt(1));
                if (nextLevel > level && level >= foldLevel) {
                    const toggle = document.createElement('a');
                    toggle.classList.add('chapter-fold-toggle');
                    toggle.classList.add('header-toggle');
                    toggle.addEventListener('click', () => {
                        li.classList.toggle('expanded');
                    });
                    const toggleDiv = document.createElement('div');
                    toggleDiv.textContent = '❱';
                    toggle.appendChild(toggleDiv);
                    span.appendChild(toggle);
                    headerToggles.push(li);
                }
            }
            li.appendChild(span);

            const currentParent = stack[stack.length - 1];
            currentParent.ol.appendChild(li);
        }

        const onThisPage = document.createElement('div');
        onThisPage.classList.add('on-this-page');
        onThisPage.append(stack[0].ol);
        const activeItemSpan = activeSection.parentElement;
        activeItemSpan.after(onThisPage);
    });

    document.addEventListener('DOMContentLoaded', reloadCurrentHeader);
    document.addEventListener('scroll', reloadCurrentHeader, { passive: true });
})();

