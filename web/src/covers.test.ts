import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { CodeCover } from './covers/code/CodeCover';
import {
  CODE_COVER_TITLE,
  DISGUISE_HEADER,
  DISGUISE_TITLE,
} from './disguise/disguise';
import { CoverSheet } from './sheet/CoverSheet';

const FORBIDDEN_RE =
  /messenger|facebook|microsoft|excel|visual studio|vs code|chat|unlock|message/i;

describe('cover screens forbidden words', () => {
  it('CodeCover renders none of the forbidden words in markup, attributes, or title', () => {
    const html = renderToStaticMarkup(
      createElement(CodeCover, {
        title: CODE_COVER_TITLE,
        status: 'Ready',
      }),
    );
    expect(CODE_COVER_TITLE).not.toMatch(FORBIDDEN_RE);
    expect(html).not.toMatch(FORBIDDEN_RE);
  });

  it('CoverSheet renders none of the forbidden words in markup, attributes, or title', () => {
    const html = renderToStaticMarkup(
      createElement(CoverSheet, {
        title: DISGUISE_HEADER,
        status: 'Ready',
      }),
    );
    expect(DISGUISE_TITLE).not.toMatch(FORBIDDEN_RE);
    expect(DISGUISE_HEADER).not.toMatch(FORBIDDEN_RE);
    expect(html).not.toMatch(FORBIDDEN_RE);
  });
});
