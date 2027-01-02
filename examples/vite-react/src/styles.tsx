import * as stylex from '@stylexjs/stylex'

export const styles = stylex
  .create(
    {
      check: { accentColor: '#5dc2af', height: '22px', marginRight: '14px', width: '22px' },
      clear: { background: 'transparent', border: 0, color: '#777', cursor: 'pointer' },
      done: { color: '#c9c9c9', textDecoration: 'line-through' },
      edit: { border: '1px solid #999', flex: 1, fontSize: '22px', padding: '8px' },
      entry: {
        border: '0',
        boxSizing: 'border-box',
        fontSize: '24px',
        outline: 'none',
        padding: '16px 16px 16px 58px',
        width: '100%',
      },
      filter: {
        background: 'transparent',
        border: '1px solid transparent',
        borderRadius: '3px',
        cursor: 'pointer',
        padding: '4px 7px',
      },
      filters: { display: 'flex', gap: '8px' },
      footer: {
        alignItems: 'center',
        borderTop: '1px solid #ededed',
        display: 'flex',
        fontSize: '14px',
        justifyContent: 'space-between',
        padding: '12px 14px',
      },
      page: {
        backgroundColor: '#f5f5f5',
        color: '#4d4d4d',
        fontFamily: 'Arial, sans-serif',
        minHeight: '100vh',
        padding: '36px 20px',
      },
      panel: { backgroundColor: '#fff', boxShadow: '0 2px 4px #0002' },
      remove: {
        background: 'transparent',
        border: 0,
        color: '#cc9a9a',
        cursor: 'pointer',
        fontSize: '26px',
      },
      row: {
        alignItems: 'center',
        borderTop: '1px solid #ededed',
        display: 'flex',
        minHeight: '58px',
        padding: '0 14px',
      },
      selected: { borderColor: '#efd5d5' },
      shell: { marginInline: 'auto', maxWidth: '550px' },
      text: { flex: 1, fontSize: '22px', overflowWrap: 'anywhere' },
      title: {
        color: '#b83f45',
        fontSize: '80px',
        fontWeight: 200,
        margin: '0 0 24px',
        textAlign: 'center',
      },
    },
  )
