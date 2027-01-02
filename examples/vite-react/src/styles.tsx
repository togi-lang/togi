import * as stylex from '@stylexjs/stylex'

export const styles = stylex
  .create(
    {
      page: {
        minHeight: '100vh',
        backgroundColor: '#f5f5f5',
        color: '#4d4d4d',
        fontFamily: 'Arial, sans-serif',
        padding: '36px 20px',
      },
      shell: { maxWidth: '550px', marginInline: 'auto' },
      title: {
        textAlign: 'center',
        fontSize: '80px',
        fontWeight: 200,
        color: '#b83f45',
        margin: '0 0 24px',
      },
      panel: { backgroundColor: '#fff', boxShadow: '0 2px 4px #0002' },
      entry: {
        width: '100%',
        boxSizing: 'border-box',
        padding: '16px 16px 16px 58px',
        border: '0',
        fontSize: '24px',
        outline: 'none',
      },
      row: {
        display: 'flex',
        alignItems: 'center',
        minHeight: '58px',
        padding: '0 14px',
        borderTop: '1px solid #ededed',
      },
      check: { marginRight: '14px', width: '22px', height: '22px', accentColor: '#5dc2af' },
      text: { flex: 1, fontSize: '22px', overflowWrap: 'anywhere' },
      done: { color: '#c9c9c9', textDecoration: 'line-through' },
      remove: {
        border: 0,
        background: 'transparent',
        color: '#cc9a9a',
        fontSize: '26px',
        cursor: 'pointer',
      },
      footer: {
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'space-between',
        padding: '12px 14px',
        borderTop: '1px solid #ededed',
        fontSize: '14px',
      },
      filters: { display: 'flex', gap: '8px' },
      filter: {
        border: '1px solid transparent',
        borderRadius: '3px',
        background: 'transparent',
        padding: '4px 7px',
        cursor: 'pointer',
      },
      selected: { borderColor: '#efd5d5' },
      clear: { border: 0, background: 'transparent', cursor: 'pointer', color: '#777' },
      edit: { flex: 1, fontSize: '22px', padding: '8px', border: '1px solid #999' },
    },
  )
